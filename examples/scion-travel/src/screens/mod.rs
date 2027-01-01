//! One module per area of the application; one function per screen.

use std::rc::Rc;

use scion::prelude::*;

use crate::media::Picture;
use crate::routes::Route;
use crate::ui::{App, hero_caption, hero_height, stage};

pub mod discover;
pub mod journeys;
pub mod map;
pub mod onboarding;
pub mod places;
pub mod saved;
pub mod system;

/// Builds whichever screen the router is on.
///
/// A screen is built once, with its bar and its head. What it shows of the atlas is in [`live`](crate::ui::live) parts of it,
/// which are built again when the atlas changes: a place that is saved on one screen is on the one behind it, and nobody loses
/// their place on a page. A form, a gallery and a map have no such part, so nothing takes away what is half typed or chosen.
pub fn screen(cx: &mut UiContext<'_>, app: App, route: &Route) {
    match route {
        Route::Welcome => onboarding::welcome(cx, app),
        Route::Taste => onboarding::taste(cx, app),
        Route::Discover => discover::discover(cx, app),
        Route::Search => discover::search(cx, app),
        Route::Filters => discover::filters(cx, app),
        Route::Collection(id) => discover::collection(cx, app, *id),
        Route::Compare => discover::compare(cx, app),
        Route::Country(id) => places::country(cx, app, *id),
        Route::City(id) => places::city(cx, app, *id),
        Route::Attraction(id) => places::attraction(cx, app, *id),
        Route::Gallery(id) => places::gallery(cx, app, *id),
        Route::Map(id) => map::map(cx, app, *id),
        Route::Saved => saved::saved(cx, app),
        Route::Lists => saved::lists(cx, app),
        Route::ListDetail(id) => saved::list_detail(cx, app, *id),
        Route::Journeys => journeys::journeys(cx, app),
        Route::Journey(id) => journeys::journey(cx, app, *id),
        Route::Day(journey, day) => journeys::day(cx, app, *journey, *day),
        Route::AddStop(journey, day) => journeys::add_stop(cx, app, *journey, *day),
        Route::JourneyForm(id) => journeys::journey_form(cx, app, *id),
        Route::Checklist(id) => journeys::checklist(cx, app, *id),
        Route::Budget(id) => journeys::budget(cx, app, *id),
        Route::Documents => system::documents(cx, app),
        Route::Notifications => system::notifications(cx, app),
        Route::Settings => system::settings(cx, app),
        Route::Traveller => system::traveller(cx, app),
        Route::Credits => places::credits(cx, app),
    }
}

/// The widest a list or a form is. It is read from top to bottom, and a row as wide as a tablet is a long way for the eye.
const READING_WIDTH: f32 = 640.0;

/// A button at the end of a page's bar.
#[derive(Clone)]
pub struct Action {
    symbol: String,
    label: String,
    run: Rc<dyn Fn()>,
}

/// A button at the end of a bar: its symbol, its name, and what it does.
pub fn action(symbol: &str, label: impl Into<String>, run: impl Fn() + 'static) -> Action {
    Action { symbol: symbol.to_string(), label: label.into(), run: Rc::new(run) }
}

fn bar(title: &str, theme: Theme, actions: Vec<Action>) -> NativeAppBar {
    let items = actions.iter().map(|action| MenuItem::new(action.label.clone()).icon(action.symbol.clone())).collect();
    NativeAppBar::new(title, theme).actions(items, move |index| {
        if let Some(action) = actions.get(index) {
            (action.run)();
        }
    })
}

/// Leaves the screen the way it came: a form goes down again, and every other page back to the side.
pub fn close(app: App) {
    if app.router.is_modal() {
        app.router.dismiss();
    } else {
        app.router.pop();
    }
}

/// `body` in the middle of a wide window, and as it is on a phone.
pub fn reading(cx: &mut UiContext<'_>, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    if Fit::of(cx.viewport()).room() > READING_WIDTH {
        ReadableContainer::new(theme).max_width(READING_WIDTH).padding(0.0).mount(cx, body);
    } else {
        body(cx);
    }
}

/// A pushed list or form: the bar with its back button, then the body, no wider than a page.
pub fn pushed(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    pushed_with(cx, app, title, Vec::new(), move |cx| reading(cx, app.theme, body));
}

/// A pushed screen that has something for the whole width, such as [`two_columns`], and buttons in its bar.
pub fn pushed_with(
    cx: &mut UiContext<'_>,
    app: App,
    title: &str,
    actions: Vec<Action>,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    bar(title, app.theme, actions).inline().back("Back", move || close(app)).page(cx, body);
}

/// Says it where the system ended the app in the background and what was typed here did not come back: it was too much to keep, or
/// the thing it was about has changed since. `typed` are the fields of this page or sheet, and the line goes with the first of them
/// that somebody writes in: it is about what was lost, and not about what comes after it.
///
/// Only where somebody types is it asked. Other pages lose how far they were scrolled, and a line about that would teach people not to
/// read the one that matters. A passcode is never kept, and nothing is said about it: no field, no line.
pub fn say_what_was_lost(cx: &mut UiContext<'_>, theme: Theme, typed: &[Field]) {
    if typed.is_empty() || !cx.started_afresh() {
        return;
    }
    let before: Vec<(Field, String)> = typed.iter().map(|field| (*field, field.value.get_untracked())).collect();
    // Once and for all: a form that was sent off is as empty as it was, and the next thing written in it is a new one.
    let is_replaced = cx.create_signal(false);
    cx.never_restores(is_replaced);
    cx.use_effect(move || {
        if before.iter().any(|(field, was)| field.value.with(|now| now != was)) {
            is_replaced.set_if_changed(true);
        }
    });
    StatusBanner::info("What you had typed here could not be kept.", theme)
        .mount(cx)
        .reactive(move |patch| patch.set_hidden(is_replaced.get()));
}

/// A page over the others, which is a form: a cross at the end of its bar, and no way back to the side.
/// `typed` are its fields: see [`say_what_was_lost`].
pub fn form(cx: &mut UiContext<'_>, app: App, title: &str, typed: Vec<Field>, body: impl FnOnce(&mut UiContext<'_>)) {
    let theme = app.theme;
    bar(title, theme, vec![action("xmark", "Close", move || close(app))]).inline().page(cx, move |cx| {
        reading(cx, theme, move |cx| {
            say_what_was_lost(cx, theme, &typed);
            body(cx);
        });
    });
}

/// A tab root: a large title that goes into the bar as the page is scrolled, then the body.
pub fn root(cx: &mut UiContext<'_>, app: App, title: &str, actions: Vec<Action>, body: impl FnOnce(&mut UiContext<'_>)) {
    bar(title, app.theme, actions).page(cx, body);
}

/// Builds the screen again when `key` changes, bar and all: for a name in the bar, or a thing that can be gone.
pub fn keyed<K: std::fmt::Debug + 'static>(
    cx: &mut UiContext<'_>,
    key: impl Fn() -> K + 'static,
    build: impl Fn(&mut UiContext<'_>, &K) + 'static,
) {
    let (build, key) = (Rc::new(build), Rc::new(key));
    let asked = Rc::clone(&key);
    // By its text: what somebody left on the page, such as an open sheet, is found again under a key that can be written down.
    cx.dynamic(ContainerKind::VStack, move || format!("{:?}", asked()), move |cx, _| {
        let (build, key) = (Rc::clone(&build), key());
        cx.vstack(move |cx| build(cx, &key)).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0))
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// The round control that floats over a picture: a symbol on an opaque disc, 44pt, named.
///
/// Opaque on purpose. A translucent button over a photograph is only legible where the photograph happens to be dark. The
/// system's own glass looks at what is behind it, and where there is one its bar is used instead ([`over_picture`]).
pub fn media_button<'a>(
    cx: &'a mut UiContext<'_>,
    symbol: &str,
    name: &str,
    theme: Theme,
    on_tap: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    let symbol = symbol.to_string();
    cx.zstack(move |cx| {
        Icon::system(symbol, 17.0, theme.ink).weight(600).mount(cx).a11y_hidden(true);
    })
    .width(Dimension::Px(theme.min_hit))
    .height(Dimension::Px(theme.min_hit))
    .flex_shrink(0.0)
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .corner_radius(theme.min_hit / 2.0)
    .background(theme.surface_elevated)
    .a11y_label(name.to_string())
    .a11y_role(A11yRole::Button)
    .haptic(HapticStyle::Light)
    .interactive_press()
    .on_tap(on_tap)
}

/// The way back and the actions of a page that begins with a picture: a bar of glass where the system has one, and otherwise
/// round buttons.
pub fn over_picture(cx: &mut UiContext<'_>, app: App, back: (&'static str, &'static str), actions: Vec<Action>) {
    let theme = app.theme;
    cx.vstack(move |cx| {
        cx.view(|_| {}).tag(SAFE_TOP_TAG).width(Dimension::Percent(100.0));
        if scion::scion_core::native::supports(scion::scion_core::native::NAV_BAR) {
            // What lies over everything is closed at the end of its bar, and what was come to is left at its start.
            if back.0.is_empty() {
                bar("", theme, actions).back(back.1, move || close(app)).mount(cx);
            } else {
                let mut actions = actions;
                actions.push(action(back.0, back.1, move || close(app)));
                bar("", theme, actions).mount(cx);
            }
            return;
        }
        cx.hstack(move |cx| {
            let symbol = if back.0.is_empty() { chevron_back(cx.viewport()) } else { back.0 };
            media_button(cx, symbol, back.1, theme, move || close(app));
            Spacer::new(cx);
            for Action { symbol, label, run } in actions {
                media_button(cx, &symbol, &label, theme, move || run());
            }
        })
        .gap(theme.s)
        .align_items(Align::Center)
        .padding(Insets::symmetric(0.0, theme.l))
        .width(Dimension::Percent(100.0));
    })
    .tag(OVER_PAGE_TAG)
    .align_self(Align::Start)
    .width(Dimension::Percent(100.0));
}

/// What a page that begins with a picture says on it.
pub struct Head {
    /// The picture.
    pub picture: &'static Picture,
    /// The small line over the title.
    pub over: String,
    /// The title, which is also what the bar says once the picture has gone.
    pub title: String,
    /// The line under it.
    pub line: String,
}

/// A page about a place, under a picture of it that runs to the top edge of the window. Pulling down stretches it, scrolling up
/// moves it at half the speed and brings a bar with the title. `actions` are asked again when the atlas changes.
pub fn hero_page(
    cx: &mut UiContext<'_>,
    app: App,
    route: Route,
    head: Head,
    actions: impl Fn() -> Vec<Action> + 'static,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    let theme = app.theme;
    let Head { picture, over, title, line } = head;
    let height = hero_height(cx.viewport(), theme, &over, &title, &line);
    let collapsed = cx.create_signal(false);
    clock_on_picture(cx, app, route, collapsed);
    cx.screen(move |cx| {
        cx.zstack(move |cx| {
            let named = title.clone();
            ParallaxHeader::new(height, title, theme)
                .room_for_chrome(2.6 * theme.min_hit)
                .track_collapse(collapsed)
                .mount(
                    cx,
                    move |cx| {
                        stage(cx, picture, height, theme, move |cx| hero_caption(cx, theme, over, named, line)).hero_of_page();
                    },
                    move |cx| {
                        cx.vstack(body).gap(theme.m).width(Dimension::Percent(100.0)).background(theme.surface);
                        cx.view(|_| {}).height(Dimension::Px(theme.xl)).width(Dimension::Percent(100.0));
                        cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
                    },
                )
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            let actions = Rc::new(actions);
            cx.dynamic(ContainerKind::VStack, move || app.store.revision(), move |cx, _| {
                let actions = actions();
                cx.vstack(move |cx| over_picture(cx, app, ("", "Back"), actions)).width(Dimension::Percent(100.0))
            })
            .tag(OVER_PAGE_TAG)
            .align_self(Align::Start)
            .width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.surface)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// Has the clock and the battery in white while `route` is shown and its picture is under them, and in the colour of the page
/// once the bar has come.
pub fn clock_on_picture(cx: &mut UiContext<'_>, app: App, route: Route, collapsed: Signal<bool>) {
    use scion::sdk::system_ui::{StatusBarContent, StatusBarStyle, set_status_bar};
    let current = app.router.select_current();
    cx.use_effect(move || {
        let is_over = !collapsed.get();
        if current.get() == route {
            let content = if is_over { StatusBarContent::LightContent } else { StatusBarContent::Default };
            set_status_bar(StatusBarStyle { content, hidden: false });
        }
    });
}

/// A gutter-padded column, for the text of an immersive screen whose media is edge to edge.
pub fn column(cx: &mut UiContext<'_>, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    let gutter = (cx.viewport().usable_width() - Fit::of(cx.viewport()).room()) / 2.0;
    cx.vstack(body)
        .gap(theme.m)
        .padding(Theme::inset_vh(theme.l, gutter))
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0));
}

/// A screen that was asked for something the atlas does not have: a place that was deleted, a
/// journey that was thrown away. Reachable by a stale deep link, so it has to be a real screen.
pub fn missing(cx: &mut UiContext<'_>, app: App, what: &str) {
    let theme = app.theme;
    let line = format!("This {what} is not in your atlas any more.");
    pushed(cx, app, "Not found", move |cx| {
        crate::ui::nothing_here(
            cx,
            "questionmark.circle",
            "Nothing here",
            &line,
            theme,
            Some(("Go back", Box::new(move || close(app)))),
        );
    });
}
