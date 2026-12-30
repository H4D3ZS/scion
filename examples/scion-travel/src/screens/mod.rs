//! One module per area of the application; one function per screen.

use scion::prelude::*;

use crate::routes::Route;
use crate::ui::App;

pub mod discover;
pub mod journeys;
pub mod onboarding;
pub mod places;
pub mod saved;
pub mod system;

/// Builds whichever screen the router is on.
///
/// A screen worked out from the atlas is built inside a [`UiContext::dynamic`] keyed on
/// [`crate::store::Store::revision`], so saving a place on one screen shows on the one behind it.
/// Without that, a screen keeps whatever it worked out when it was pushed. The screens left out
/// are the ones that must *not* be rebuilt under the traveller: a form would lose what is
/// half-typed, a gallery the page it is on, a map the pin it has selected.
pub fn screen(cx: &mut UiContext<'_>, app: App, route: &Route) {
    if route.follows_the_atlas() {
        let route = *route;
        cx.dynamic(
            ContainerKind::VStack,
            move || app.store.revision(),
            move |cx, _| {
                cx.vstack(move |cx| build(cx, app, &route))
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    } else {
        build(cx, app, route);
    }
}

fn build(cx: &mut UiContext<'_>, app: App, route: &Route) {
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
        Route::Map(id) => places::map(cx, app, *id),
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
    }
}

/// The widest a list or a form is. It is read from top to bottom, and a row as wide as a tablet is a long way for the eye.
const READING_WIDTH: f32 = 640.0;

/// A pushed list or form: the bar with its back button, then the body, no wider than a page.
pub fn pushed(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    let theme = app.theme;
    pushed_wide(cx, app, title, move |cx| {
        if Fit::of(cx.viewport()).room() > READING_WIDTH {
            ReadableContainer::new(theme).max_width(READING_WIDTH).padding(0.0).mount(cx, body);
        } else {
            body(cx);
        }
    });
}

/// A pushed screen that has something for the whole width, such as [`two_columns`].
pub fn pushed_wide(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    let (theme, router) = (app.theme, app.router);
    let title = title.to_string();
    PageScaffold::new(theme).mount(cx, move |cx| {
        app_bar_with_back(cx, title, theme, move || router.pop());
        body(cx);
    });
}

/// A tab root: the large title that collapses into the pinned bar, then the body.
pub fn root(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    let theme = app.theme;
    PageScaffold::new(theme).dock_clearance(96.0).mount_with_large_title(cx, title, body);
}

/// The round control that floats over media: a symbol on an opaque disc, 44pt, named.
///
/// Opaque on purpose. A translucent chrome button over a photograph is only legible where the
/// photograph happens to be dark, and the headless contrast audit cannot prove a photograph.
pub fn media_button<'a>(
    cx: &'a mut UiContext<'_>,
    symbol: &str,
    name: &str,
    theme: Theme,
    on_tap: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    let symbol = symbol.to_string();
    cx.zstack(move |cx| {
        Icon::system(symbol, 17.0, theme.ink).mount(cx).a11y_hidden(true);
    })
    .width(Dimension::Px(theme.min_hit))
    .height(Dimension::Px(theme.min_hit))
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .corner_radius(theme.min_hit / 2.0)
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .a11y_label(name.to_string())
    .a11y_role(A11yRole::Button)
    .haptic(HapticStyle::Light)
    .interactive_press()
    .on_tap(on_tap)
}

/// The floating row over an immersive screen's media: back on the left, anything else on the
/// right, below the status bar.
fn floating_chrome(cx: &mut UiContext<'_>, app: App, actions: impl FnOnce(&mut UiContext<'_>)) {
    let (theme, router) = (app.theme, app.router);
    cx.vstack(move |cx| {
        cx.view(|_| {}).tag(SAFE_TOP_TAG).width(Dimension::Percent(100.0));
        cx.hstack(move |cx| {
            media_button(cx, chevron_back(cx.viewport()), "Back", theme, move || router.pop());
            Spacer::new(cx);
            actions(cx);
        })
        .gap(theme.s)
        .align_items(Align::Center)
        .padding(Theme::inset_vh(theme.s, theme.m))
        .width(Dimension::Percent(100.0));
    })
    .align_self(Align::Start)
    .width(Dimension::Percent(100.0));
}

/// A screen whose media runs to the very top of the phone: no bar, no gutters, the hero under the
/// status bar, and the back control floating below the inset.
///
/// Use [`column`] inside `body` for anything that is text rather than media.
pub fn immersive(
    cx: &mut UiContext<'_>,
    app: App,
    actions: impl FnOnce(&mut UiContext<'_>),
    body: impl FnOnce(&mut UiContext<'_>),
) {
    let theme = app.theme;
    cx.screen(move |cx| {
        cx.zstack(move |cx| {
            cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                    body(cx);
                    cx.view(|_| {}).height(Dimension::Px(theme.xl)).width(Dimension::Percent(100.0));
                cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .min_height(Dimension::Px(0.0));
            floating_chrome(cx, app, actions);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.surface)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0))
    .avoid_keyboard(KeyboardBehavior::PadBottom);
}

/// An immersive screen whose hero **collapses**: pulling down stretches it, scrolling up moves it
/// at half speed and fades a compact bar in over it. Everything tracks the native scroll offset.
pub fn collapsing(
    cx: &mut UiContext<'_>,
    app: App,
    title: &str,
    header_height: f32,
    actions: impl FnOnce(&mut UiContext<'_>) + 'static,
    header: impl FnOnce(&mut UiContext<'_>),
    body: impl FnOnce(&mut UiContext<'_>),
) {
    let theme = app.theme;
    let title = title.to_string();
    cx.screen(move |cx| {
        cx.zstack(move |cx| {
            // The back control and the actions float over the header while it is open, and over
            // the compact bar once it has collapsed, so the bar keeps room for them at both ends.
            ParallaxHeader::new(header_height, title, theme)
                .room_for_chrome(theme.min_hit)
                .mount(cx, header, move |cx| {
                body(cx);
                    cx.view(|_| {}).height(Dimension::Px(theme.xl)).width(Dimension::Percent(100.0));
                    cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            floating_chrome(cx, app, actions);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.surface)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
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
    let (theme, router) = (app.theme, app.router);
    let line = format!("This {what} is not in your atlas any more.");
    pushed(cx, app, "Not found", move |cx| {
        crate::ui::nothing_here(
            cx,
            "questionmark.circle",
            "Nothing here",
            &line,
            theme,
            Some(("Go back", Box::new(move || router.pop()))),
        );
    });
}
