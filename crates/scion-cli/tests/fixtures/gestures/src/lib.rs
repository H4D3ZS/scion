//! Zoom, a row that is dragged to another place, a card that grows, and a figure that rolls. Each says what it does in a text,
//! so that what a finger did can be read off the screen as well as seen.

use scion::prelude::*;
use scion::scion_core::{ImageSource, SpringConfig, ZoomMotionConfig};
use scion::scion_ui::gestures::{ReorderableList, zoomable_image};
use scion::scion_ui::motion::{MotionModifiers, animated_counter};

#[path = "../../../../../../benchmarks/perf/app/src/png.rs"]
mod png;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Zoom,
    Reorder,
    Grow,
    Counter,
    /// Rows of a text and a button, which give way by themselves.
    Rows,
}

impl Page {
    const ALL: [Self; 5] = [Self::Zoom, Self::Reorder, Self::Grow, Self::Counter, Self::Rows];
}

impl Route for Page {
    fn route_id(&self) -> String {
        format!("{self:?}")
    }

    fn from_route_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.route_id() == id)
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        Self::ALL.into_iter().map(Into::into).collect()
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let asked = std::env::args().nth(1).and_then(|id| Page::from_route_id(&id));
        let router = Router::create_with_tabs(cx, vec![asked.unwrap_or(Page::Zoom)]);
        RouterHost::new(router).mount(cx, screen);
    });
}

fn screen(cx: &mut UiContext<'_>, page: &Page) {
    let theme = Theme::light();
    match page {
        Page::Zoom => zoom(cx, theme),
        Page::Reorder => reorder(cx, theme),
        Page::Grow => PageScaffold::new(theme).mount(cx, |cx| grow(cx, theme)),
        Page::Counter => PageScaffold::new(theme).mount(cx, |cx| counter(cx, theme)),
        Page::Rows => PageScaffold::new(theme).mount(cx, |cx| rows(cx, theme)),
    };
}

fn zoom(cx: &mut UiContext<'_>, theme: Theme) {
    cx.screen(|cx| {
        cx.text("Zoom").text_style(TextStyle::title(theme));
        zoomable_image(cx, ImageSource::Bytes(png::photo(3, 256)), "A pattern", ZoomMotionConfig::new().turns())
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(420.0))
            .background(0x1111_11FF);
        cx.text("Two fingers, a double tap, and one finger once it is large").text_style(TextStyle::caption(theme));
    })
    .gap(theme.m)
    .padding(Theme::inset(theme.m))
    .background(theme.surface);
}

const TRIPS: [&str; 6] = ["Kyoto", "Lisbon", "Oaxaca", "Tromsø", "Hanoi", "Porto"];

fn reorder(cx: &mut UiContext<'_>, theme: Theme) {
    let trips = cx.create_signal((0..40).map(|i| format!("{} {}", TRIPS[i % TRIPS.len()], i + 1)).collect::<Vec<_>>());
    cx.screen(move |cx| {
        cx.reactive_text(move || trips.with(|trips| format!("First: {}, {}, {}", trips[0], trips[1], trips[2])))
            .text_style(TextStyle::label(theme))
            .test_id("order");
        ReorderableList::new(56.0, 600.0)
            .gap(8.0)
            .mount(
                cx,
                move || trips.with(Vec::len),
                move |from, to| trips.update(|trips| trips.swap(from, to)),
                move |cx, row| {
                    cx.hstack(move |cx| {
                        cx.reactive_text(move || trips.with(|trips| trips.get(row.get()).cloned().unwrap_or_default()))
                            .text_style(TextStyle::body(theme))
                            .flex_grow(1.0);
                    })
                    .align_items(Align::Center)
                    .padding(Theme::inset(theme.m))
                    .height(Dimension::Percent(100.0))
                    .width(Dimension::Percent(100.0))
                    .background(theme.surface_elevated)
                    .border(theme.hairline_width, theme.hairline)
                    .corner_radius(theme.radius_card);
                },
            )
            .width(Dimension::Percent(100.0));
    })
    .gap(theme.m)
    .padding(Theme::inset(theme.m))
    .background(theme.surface);
}

fn grow(cx: &mut UiContext<'_>, theme: Theme) {
    let open = cx.create_signal(false);
    cx.vstack(move |cx| {
        cx.text("Harbour hotel").text_style(TextStyle::title(theme));
        cx.image(ImageSource::Bytes(png::photo(7, 256)))
            .content_mode(ContentMode::Cover)
            .a11y_label("A pattern")
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_min_height(Dimension::Px(if open.get() { 260.0 } else { 80.0 })));
        cx.text("Two nights, breakfast, and a view of the boats").text_style(TextStyle::body(theme));
    })
    .gap(theme.s)
    .padding(Theme::inset(theme.m))
    .background(theme.surface_elevated)
    .corner_radius(theme.radius_card)
    .reactive(move |patch| patch.set_min_width(Dimension::Percent(if open.get() { 100.0 } else { 60.0 })))
    .layout_transition(SpringConfig::new(2.0, 0.0))
    .test_id("card")
    .a11y_label("The card")
    .on_tap(move || open.update(|open| *open = !*open));
}

fn counter(cx: &mut UiContext<'_>, theme: Theme) {
    let nights = cx.create_signal(128i64);
    animated_counter(cx, move || nights.get() as f64, |nights| format!("{nights:.0} nights"), TextStyle::display(theme));
    button(cx, "One more", ButtonVariant::Primary, theme).on_tap(move || nights.update(|nights| *nights += 1));
    button(cx, "Ten fewer", ButtonVariant::Secondary, theme).on_tap(move || nights.update(|nights| *nights -= 10));
}

fn rows(cx: &mut UiContext<'_>, theme: Theme) {
    for (text, action) in [
        ("Milk", "Remove"),
        ("Tomatoes from the market on the square", "Remove"),
        ("Entertainment and everything around it", "Change the budget"),
    ] {
        cx.hstack(|cx| {
            cx.text(text).text_style(TextStyle::body(theme)).flex_grow(1.0).min_width(Dimension::Px(0.0));
            button(cx, action, ButtonVariant::Secondary, theme).width(Dimension::Auto).on_tap(|| {});
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    }
}
