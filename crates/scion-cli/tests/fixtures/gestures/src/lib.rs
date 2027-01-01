//! Zoom, a row that is dragged to another place, a card that grows, a card that opens into a page, and a figure that rolls. Each says what it does in a text,
//! so that what a finger did can be read off the screen as well as seen.

use scion::prelude::*;
use scion::scion_core::{ContainerKind, ImageSource, PanEvent, PanMotionAxis, PanMotionConfig, Preset, SpringConfig, ZoomMotionConfig};
use scion::scion_ui::gestures::{ReorderableList, move_onto, zoomable_image};
use scion::scion_ui::hero::{self, Heroic};
use scion::scion_ui::motion::{MotionModifiers, animated_counter};

#[path = "../../../../../../benchmarks/perf/app/src/png.rs"]
mod png;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// The others, by name.
    All,
    Zoom,
    Reorder,
    Grow,
    Counter,
    /// Rows of a text and a button, which give way by themselves.
    Rows,
    /// Cards that open into pages, and pages that a finger takes back into them.
    Cards,
    /// A card that is flicked, and one that leaves.
    Hand,
    Place(usize),
}

impl Page {
    const ALL: [Self; 9] =
        [Self::All, Self::Zoom, Self::Reorder, Self::Grow, Self::Counter, Self::Rows, Self::Cards, Self::Hand, Self::Place(0)];
}

impl Route for Page {
    fn route_id(&self) -> String {
        format!("{self:?}")
    }

    fn from_route_id(id: &str) -> Option<Self> {
        if let Some(place) = id.strip_prefix("Place(").and_then(|rest| rest.strip_suffix(')')) {
            return place.parse().ok().map(Self::Place);
        }
        Self::ALL.into_iter().find(|page| page.route_id() == id)
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        Self::ALL.into_iter().map(Into::into).collect()
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let asked = std::env::args().nth(1).and_then(|id| Page::from_route_id(&id));
        let router = Router::create_with_tabs(cx, vec![asked.unwrap_or(Page::All)]);
        RouterHost::new(router).mount(cx, move |cx, page| screen(cx, router, page));
    });
}

scion::android_entry!(build_app);

fn screen(cx: &mut UiContext<'_>, router: Router<Page>, page: &Page) {
    let theme = Theme::light();
    match page {
        Page::All => all(cx, router, theme),
        Page::Zoom => zoom(cx, theme),
        Page::Reorder => reorder(cx, theme),
        Page::Grow => page_of(cx, theme, grow),
        Page::Counter => page_of(cx, theme, counter),
        Page::Rows => page_of(cx, theme, rows),
        Page::Cards => cards(cx, router, theme),
        Page::Hand => page_of(cx, theme, hand),
        Page::Place(place) => place_page(cx, router, *place, theme),
    }
}

fn all(cx: &mut UiContext<'_>, router: Router<Page>, theme: Theme) {
    PageScaffold::new(theme).mount(cx, move |cx| {
        for page in &Page::ALL[1..8] {
            let page = page.clone();
            button(cx, &page.route_id(), ButtonVariant::Secondary, theme).on_tap(move || router.push(page.clone()));
        }
    });
}

fn page_of(cx: &mut UiContext<'_>, theme: Theme, content: fn(&mut UiContext<'_>, Theme)) {
    PageScaffold::new(theme).mount(cx, |cx| content(cx, theme));
}

/// A card that says how fast the finger was that let go of it, and one that is taken out of the tree.
fn hand(cx: &mut UiContext<'_>, theme: Theme) {
    let (told, shown) = (cx.create_signal(String::from("Not flicked")), cx.create_signal(true));
    cx.reactive_text(move || told.get()).text_style(TextStyle::label(theme));
    cx.view(|_| {})
        .width(160.0)
        .height(100.0)
        .corner_radius(theme.radius_card)
        .background(theme.accent)
        .a11y_label("The card to flick")
        .on_pan_motion(PanMotionConfig::new(PanMotionAxis::X).snap_x(vec![0.0]))
        .on_pan(move |event| {
            if let PanEvent::Ended { vx, .. } = event {
                told.set(format!("Flicked at {vx:.0}"));
            }
        });
    button(cx, "Take it away", ButtonVariant::Secondary, theme).on_tap(move || shown.update(|shown| *shown = !*shown));
    cx.keyed(ContainerKind::VStack, move || if shown.get() { vec![0u8] } else { vec![] }, move |cx, _| {
        cx.view(|_| {}).width(160.0).height(100.0).corner_radius(theme.radius_card).background(0xD92D_20FF).exiting(Preset::FadeOutDown(40.0))
    });
}

fn zoom(cx: &mut UiContext<'_>, theme: Theme) {
    // In the dark there is no double tap, so two quick ones are two taps: the views stay when the phone goes dark, and have to be told.
    let config = ZoomMotionConfig::new().turns();
    let config = if cx.viewport().dark_mode { config.double_tap(None) } else { config };
    let taps = cx.create_signal(0);
    cx.screen(|cx| {
        cx.text("Zoom").text_style(TextStyle::title(theme));
        zoomable_image(cx, ImageSource::Bytes(png::photo(3, 256)), "A pattern", config)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(420.0))
            .background(0x1111_11FF)
            .on_tap(move || taps.update(|taps| *taps += 1));
        cx.reactive_text(move || format!("Taps: {}", taps.get())).text_style(TextStyle::caption(theme));
        cx.text("Two fingers, a double tap, and one finger once it is large").text_style(TextStyle::caption(theme));
    })
    .gap(theme.m)
    .padding(Theme::inset(theme.m))
    .background(theme.surface);
}

const TRIPS: [&str; 6] = ["Kyoto", "Lisbon", "Oaxaca", "Tromsø", "Hanoi", "Porto"];

fn reorder(cx: &mut UiContext<'_>, theme: Theme) {
    let trips = cx.create_signal((0..40).map(|i| format!("{} {}", TRIPS[i % TRIPS.len()], i + 1)).collect::<Vec<_>>());
    let opened = cx.create_signal(String::new());
    cx.screen(move |cx| {
        cx.reactive_text(move || trips.with(|trips| format!("First: {}, {}, {}", trips[0], trips[1], trips[2])))
            .text_style(TextStyle::label(theme))
            .test_id("order");
        cx.reactive_text(move || format!("Opened: {}", opened.get())).text_style(TextStyle::caption(theme));
        ReorderableList::new(56.0, 600.0)
            .gap(8.0)
            .mount(
                cx,
                move || trips.get(),
                move |trip, onto| trips.update(|trips| move_onto(trips, String::clone, trip, onto)),
                move |cx, row| {
                    cx.hstack(move |cx| {
                        cx.reactive_text(move || trips.with(|trips| trips.get(row.get()).cloned().unwrap_or_default()))
                            .text_style(TextStyle::body(theme))
                            .flex_grow(1.0);
                        // A row can be lifted by it all the same.
                        button(cx, "Open", ButtonVariant::Ghost, theme).width(Dimension::Auto).on_tap(move || {
                            opened.set(trips.with(|trips| trips.get(row.get_untracked()).cloned().unwrap_or_default()));
                        });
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

/// A card that changes both its sides, with what must not change in it: the shape of a text and of a picture, a switch that is on,
/// and a mark that the app itself has drawn 40 points beside its place.
fn grow(cx: &mut UiContext<'_>, theme: Theme) {
    let (open, booked) = (cx.create_signal(false), cx.create_signal(true));
    cx.vstack(move |cx| {
        cx.text("Harbour hotel").text_style(TextStyle::title(theme));
        cx.image(ImageSource::Bytes(png::photo(7, 256)))
            .content_mode(ContentMode::Cover)
            .a11y_label("A pattern")
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| {
                let height = Dimension::Px(if open.get() { 260.0 } else { 80.0 });
                patch.set_min_height(height);
                patch.set_max_height(height);
            });
        cx.hstack(move |cx| {
            cx.text("Booked").text_style(TextStyle::body(theme)).flex_grow(1.0);
            cx.switch(booked).a11y_label("Booked");
        })
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
        cx.view(|_| {})
            .width(24.0)
            .height(24.0)
            .corner_radius(12.0)
            .background(theme.accent)
            .transform(scion::scion_core::Transform { translate_x: 40.0, ..Default::default() });
    })
    .gap(theme.s)
    .padding(Theme::inset(theme.m))
    .background(theme.surface_elevated)
    .corner_radius(theme.radius_card)
    .align_self(Align::Start)
    .width(Dimension::Percent(100.0))
    .reactive(move |patch| patch.set_max_width(Dimension::Percent(if open.get() { 100.0 } else { 60.0 })))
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

/// Two columns, so that cards lie at both sides, and enough of them that some are scrolled half away.
fn cards(cx: &mut UiContext<'_>, router: Router<Page>, theme: Theme) {
    PageScaffold::new(theme).mount(cx, move |cx| {
        cx.text("Places").text_style(TextStyle::title(theme));
        cx.auto_grid(150.0, move |cx| {
            for place in 0..12 {
                let key = format!("place-{place}");
                cx.zstack(move |cx| {
                    cx.image(ImageSource::Bytes(png::photo(place as u32 % 5 + 1, 256)))
                        .content_mode(ContentMode::Cover)
                        .a11y_hidden(true)
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Percent(100.0));
                    cx.text(TRIPS[place % TRIPS.len()]).text_style(TextStyle::body(theme).color(0xFFFF_FFFF));
                })
                .height(Dimension::Px(200.0))
                .corner_radius(theme.radius_card)
                .a11y_label(format!("{} {}", TRIPS[place % TRIPS.len()], place + 1))
                .a11y_role(A11yRole::Button)
                .interactive_press()
                .hero(key.clone())
                .on_tap(move || {
                    hero::push(router, &key, Page::Place(place));
                });
            }
        })
        .gap(theme.m);
    });
}

fn place_page(cx: &mut UiContext<'_>, router: Router<Page>, place: usize, theme: Theme) {
    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        cx.image(ImageSource::Bytes(png::photo(place as u32 % 5 + 1, 256)))
            .content_mode(ContentMode::Cover)
            .a11y_label("A pattern")
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(420.0))
            .hero_of_page();
        cx.vstack(move |cx| {
            cx.text(TRIPS[place % TRIPS.len()]).text_style(TextStyle::title(theme));
            cx.text("Drag from the left edge: the page follows the finger, and goes into its card.")
                .text_style(TextStyle::body(theme));
            button(cx, "Back", ButtonVariant::Secondary, theme).on_tap(move || {
                router.pop();
            });
        })
        .gap(theme.m)
        .padding(Theme::inset(theme.m));
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0))
    .background(theme.surface);
}
