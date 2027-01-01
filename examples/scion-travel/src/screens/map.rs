//! Screen 12: the sights of a city where they are. A real map where the platform has one to give, which is Apple's on an
//! iPhone and a Mac, and otherwise a plan that is drawn here: true to the ground, without streets, and it says so.

use scion::prelude::*;
use scion_plugin_apple_mapkit::{AppleMapkitPlugin, json};

use crate::data::{Attraction, PlaceKind, PlaceRef};
use crate::domain::sights::{plotted, region};
use crate::media::of_place;
use crate::routes::Route;
use crate::ui::{App, attraction_line, fly_to, flight_key, thumb_row};

/// What a drawn plan is, in the words of the application.
const PLAN: &str = "A drawn plan. Distances are true, and streets are not on it.";
/// How high it is on a card, without those words.
const PLAN_HEIGHT: f32 = 170.0;

/// The view of the system's own map, if this build has one.
fn system_map() -> Option<impl Into<scion::scion_core::NativeViewSlot>> {
    AppleMapkitPlugin::linked().ok()?.map_view().ok()
}

/// What the system's map shows: every one of `sights`, or the one that is `chosen`, a little closer.
fn shows(name: &str, sights: &[Attraction], chosen: Option<usize>) -> String {
    let places: Vec<(f64, f64)> = sights.iter().map(|sight| sight.place).collect();
    let ((latitude, longitude), metres) = match chosen.and_then(|index| places.get(index)) {
        Some(place) => (*place, 1_600.0),
        None => region(&places),
    };
    let markers: Vec<_> = (sights.iter())
        .map(|sight| json!({ "id": sight.id.to_string(), "title": sight.name, "latitude": sight.place.0, "longitude": sight.place.1 }))
        .collect();
    json!({ "name": name, "latitude": latitude, "longitude": longitude, "span_meters": metres, "markers": markers }).to_string()
}

/// A map to look at, on a page about something else. Touching it opens the one that can be moved.
pub fn map_card(cx: &mut UiContext<'_>, app: App, city: u32, sights: &[Attraction]) {
    let theme = app.theme;
    let sights = sights.to_vec();
    let name = app.store.city_name(city);
    let count = sights.len();
    let width = Fit::of(cx.viewport()).room();
    let words = TextStyle::caption(theme).color(theme.ink);
    let foot = Fit::of(cx.viewport()).within(width - 2.0 * theme.l).height(PLAN, words, 8) + 2.0 * theme.s;
    let is_real = system_map().is_some();
    let spoken = if count == 1 { format!("Map, {}", sights[0].name) } else { format!("Map of {name}, {count} places") };
    cx.zstack(move |cx| {
        if let Some(slot) = system_map() {
            cx.platform_view_with(slot, shows(&format!("card-{city}-{count}"), &sights, (count == 1).then_some(0)))
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .a11y_hidden(true);
        } else {
            let places: Vec<(f64, f64)> = sights.iter().map(|sight| sight.place).collect();
            // What kind of picture it is stands under the plan and not over it: a place may lie at its southern end.
            cx.vstack(move |cx| {
                cx.zstack(move |cx| plan(cx, theme, (width, PLAN_HEIGHT), &plotted(&places), |_, _| {}))
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(PLAN_HEIGHT))
                    .flex_shrink(0.0);
                cx.text(PLAN)
                    .text_style(words)
                    .padding(Theme::inset_vh(theme.s, theme.l))
                    .width(Dimension::Percent(100.0))
                    .flex_grow(1.0)
                    .background(theme.surface_elevated);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        }
        // The card opens a map; it is not one. So a touch goes to this and not to the view under it.
        cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)).a11y_hidden(true);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(if is_real { 200.0 } else { PLAN_HEIGHT + foot }))
    .corner_radius(theme.radius_card)
    .background(theme.stage)
    .a11y_group()
    .a11y_label(spoken)
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || app.router.present(Route::Map(city)));
}

/// A plan: rings around the middle for the distance, and `pin(cx, index)` where each place is.
fn plan(
    cx: &mut UiContext<'_>,
    theme: Theme,
    (width, height): (f32, f32),
    at: &[(f32, f32)],
    pin: impl Fn(&mut UiContext<'_>, usize) + 'static,
) {
    // A plan is not mirrored. Where one reads from the right, a pin is placed from the right edge, so as far from the left.
    let is_rtl = cx.viewport().direction.is_rtl();
    // One scale for both directions: the plan is as large as the shorter side.
    let side = width.min(height);
    let corner = ((width - side) / 2.0, (height - side) / 2.0);
    let at = at.to_vec();
    cx.zstack(move |cx| {
        for ring in [0.96f32, 0.64, 0.32] {
            let size = side * ring;
            cx.view(|_| {})
                .width(Dimension::Px(size))
                .height(Dimension::Px(size))
                .flex_shrink(0.0)
                .align_self(Align::Center)
                .corner_radius(size / 2.0)
                .border(1.0, theme.hairline)
                .a11y_hidden(true);
        }
    })
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0))
    .background(theme.stage);
    for (index, (x, y)) in at.into_iter().enumerate() {
        let hit = theme.min_hit;
        let (left, top) = (corner.0 + x * side - hit / 2.0, corner.1 + y * side - hit / 2.0);
        let margin = if is_rtl {
            Insets { top, right: (width - left - hit).max(0.0), ..Insets::ZERO }
        } else {
            Insets { top, left: left.max(0.0), ..Insets::ZERO }
        };
        let pin = &pin;
        cx.zstack(move |cx| {
            cx.view(|_| {})
                .width(Dimension::Px(18.0))
                .height(Dimension::Px(18.0))
                .corner_radius(9.0)
                .background(theme.accent)
                .border(3.0, theme.surface_elevated);
            pin(cx, index);
        })
        .width(Dimension::Px(hit))
        .height(Dimension::Px(hit))
        .align_self(Align::Start)
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .margin(margin);
    }
}

/// 12 — a city's sights on a map that fills the window, with a card for each at its foot. Turning the cards moves the map, and
/// touching a pin turns the cards.
pub fn map(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    if store.city(id).is_none() {
        super::missing(cx, app, "map");
        return;
    }
    let sights = store.attractions_of(id);
    if sights.is_empty() {
        super::pushed(cx, app, "Map", move |cx| {
            crate::ui::nothing_here(cx, "mappin", "Nothing to plot", "No places in this city have been written up.", theme, None);
        });
        return;
    }
    // Nothing is chosen at first, and all of them are to be seen.
    let chosen = cx.create_signal(None::<usize>);
    cx.restores(chosen);
    let viewport = cx.viewport();
    let name = store.city_name(id);
    let count = sights.len();
    let slot = system_map();
    let is_real = slot.is_some();
    if is_real {
        follow_pins(cx, sights.clone(), chosen);
    }

    cx.screen(move |cx| {
        cx.zstack(move |cx| {
            if let Some(slot) = slot {
                let (all, map_name) = (sights.clone(), format!("map-{id}"));
                let (first, spoken) = (shows(&map_name, &all, None), format!("Map of {name}"));
                cx.platform_view_with(slot, first)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .a11y_label(spoken)
                    .reactive(move |patch| patch.set_platform_params(shows(&map_name, &all, chosen.get())));
            } else {
                let places: Vec<(f64, f64)> = sights.iter().map(|sight| sight.place).collect();
                let names: Vec<String> = sights.iter().map(|sight| sight.name.clone()).collect();
                let foot = card_height(viewport, theme, app, &sights) + theme.xxl;
                let height = (viewport.usable_height() - theme.min_hit - foot).max(180.0);
                cx.vstack(move |cx| {
                    cx.view(|_| {}).tag(SAFE_TOP_TAG);
                    cx.view(|_| {}).height(Dimension::Px(theme.min_hit));
                    cx.zstack(move |cx| {
                        plan(cx, theme, (viewport.usable_width(), height), &plotted(&places), move |cx, index| {
                            let label = format!("{}, pin {} of {count}", names[index], index + 1);
                            cx.view(|_| {})
                                .width(Dimension::Px(theme.min_hit))
                                .height(Dimension::Px(theme.min_hit))
                                .corner_radius(theme.min_hit / 2.0)
                                .a11y_label(label)
                                .a11y_role(A11yRole::Button)
                                .reactive(move |patch| {
                                    let is_chosen = chosen.get() == Some(index);
                                    patch.set_a11y_state(A11yState::selected(is_chosen));
                                    patch.set_background_color(if is_chosen { theme.accent_soft } else { theme.transparent });
                                })
                                .haptic(HapticStyle::Selection)
                                .on_tap(move || chosen.set(Some(index)));
                        });
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(height));
                    note_line(cx, theme);
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .background(theme.stage);
            }
            cards(cx, app, sights, chosen);
            super::over_picture(cx, app, ("xmark", "Close"), Vec::new());
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.stage)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

fn note_line(cx: &mut UiContext<'_>, theme: Theme) {
    cx.text(PLAN)
        .text_style(TextStyle::caption(theme).color(theme.ink))
        .text_align(TextAlign::Center)
        .padding(Insets::symmetric(0.0, theme.l))
        .width(Dimension::Percent(100.0));
}

/// Turns the cards to the pin that is touched on the system's map.
fn follow_pins(cx: &mut UiContext<'_>, sights: Vec<Attraction>, chosen: Signal<Option<usize>>) {
    let Ok(plugin) = AppleMapkitPlugin::linked() else { return };
    cx.spawn(async move {
        let mut events = plugin.watch_map();
        while let Some(Ok(event)) = events.next().await {
            let touched = event.marker.filter(|_| event.event == "marker").and_then(|id| id.parse::<u32>().ok());
            if let Some(index) = touched.and_then(|id| sights.iter().position(|sight| sight.id == id)) {
                chosen.set_if_changed(Some(index));
            }
        }
    });
}

/// How high the cards are: a picture beside the words, and more where the words are larger.
fn card_height(viewport: Viewport, theme: Theme, app: App, sights: &[Attraction]) -> f32 {
    let room = (Fit::of(viewport).room() - 2.0 * theme.m).min(420.0);
    let large = viewport.font_scale > 1.4;
    let fit = Fit::of(viewport).within(if large { room } else { room - 76.0 - 14.0 - 2.0 * theme.m });
    let unit = app.currency();
    let words = sights.iter().map(|sight| {
        fit.height(&sight.name, TextStyle::body(theme).weight(600), 2)
            + fit.height(&sight.tagline, TextStyle::label(theme), 2)
            + fit.height(&attraction_line(sight, &unit), TextStyle::caption(theme).weight(600), 2)
    });
    let words = words.fold(0.0, f32::max) + 8.0;
    (if large { 76.0 + theme.m + words } else { words.max(84.0) }) + 2.0 * theme.m
}

/// A card for each sight, at the foot of the map.
fn cards(cx: &mut UiContext<'_>, app: App, sights: Vec<Attraction>, chosen: Signal<Option<usize>>) {
    let theme = app.theme;
    let viewport = cx.viewport();
    let height = card_height(viewport, theme, app, &sights);
    let fit = Fit::of(viewport);
    let width = fit.room().min(420.0);
    // The one that was chosen when the application was ended is chosen still.
    let page = cx.create_signal(chosen.get_untracked().unwrap_or(0));
    cx.never_restores(page);
    let (count, margin) = (sights.len(), fit.margin());
    // A card that is turned to is the one that is chosen. The first one is not, until somebody moves the cards.
    cx.use_effect(move || {
        let page = page.get();
        if page != chosen.get_untracked().unwrap_or(0) {
            chosen.set(Some(page));
        }
    });
    cx.vstack(move |cx| {
        let rail = cx
            .scroll_view(ScrollAxis::Horizontal, move |cx| {
                for (index, sight) in sights.into_iter().enumerate() {
                    let place = PlaceRef::new(PlaceKind::Attraction, sight.id);
                    let key = flight_key("map", place);
                    let (picture_key, spoken) = (key.clone(), format!("{}, {}", sight.name, sight.tagline));
                    let line = attraction_line(&sight, &app.currency());
                    cx.vstack(move |cx| {
                        in_room(cx, width - 2.0 * theme.m, |cx| {
                            thumb_row(cx, app, of_place(place), Some(picture_key), sight.name.clone(), sight.tagline.clone(), Some(line));
                        });
                    })
                    .padding(Theme::inset(theme.m))
                    .width(Dimension::Px(width))
                    .height(Dimension::Px(height))
                    .flex_shrink(0.0)
                    .justify_content(Justify::Center)
                    .corner_radius(theme.radius_card)
                    .background(theme.surface_elevated)
                    .shadow(Shadow::new(0x0000_0033, 6.0, 20.0))
                    .a11y_group()
                    .a11y_label(spoken)
                    .a11y_role(A11yRole::Button)
                    .reactive(move |patch| {
                        let is_chosen = chosen.get() == Some(index);
                        patch.set_a11y_state(A11yState::selected(is_chosen));
                    })
                    .interactive_press()
                    // The map is a page of its own over the others. It goes, and the sight comes in its place.
                    .on_tap(move || {
                        app.router.dismiss_animated(false);
                        fly_to(app, key.clone(), place);
                    });
                }
            })
            .tag(scion::scion_core::native::PAGED)
            .gap(theme.s)
            .height(Dimension::Px(height + theme.l + 14.0))
            .on_event(EventKind::Scroll, move |payload| {
                if let EventPayload::Scroll { x, .. } = payload {
                    page.set_if_changed(((x / (width + theme.s)).round().max(0.0) as usize).min(count - 1));
                }
            });
        let rail = edge_to_edge(rail, 0.0)// The credit of the map is under the cards, and has to be read.
            .padding(Insets { bottom: theme.l + 14.0, left: margin, right: margin, top: 0.0 });
        let rail = rail.id();
        cx.use_effect(move || {
            if let Some(index) = chosen.get().filter(|index| page.get_untracked() != *index) {
                page.set(index);
                scroll_to_x(rail, index as f32 * (width + theme.s), true);
            }
        });
        cx.view(|_| {}).tag(SAFE_BOTTOM_TAG);
    })
    .align_self(Align::End)
    .width(Dimension::Percent(100.0));
}
