//! The Travel Lab's acceptance gate: every one of the twenty-six screens of
//! `docs/TRAVEL_LAB_SPEC.md`, built headlessly over the generated world and audited for
//!
//! 1. horizontal overflow at 320 / 375 / 430 / 768pt,
//! 2. 44pt tap targets with a VoiceOver name on every control,
//! 3. WCAG contrast against the actual composited background, in light and dark — **including the
//!    text that sits over media**, which is the thing this application does that Finance does not,
//! 4. system symbols that exist (an unknown one draws nothing and merely looks empty),
//!
//! and for the two things a compile check cannot see: that every screen puts something on the
//! phone, and that nothing is built which nothing navigates to.

mod common;

use common::{Harness, WIDTHS, viewport};
use scion_travel::data::Day;
use scion_travel::routes::Route;
use scion_travel::store::Store;
use scion_travel::ui::App;
use scion_travel::{begin, build_screen, set_today, theme_for};
use scion_ui::prelude::Route as RouteTrait;
use scion_ui::prelude::*;

/// The day every test pins the application to, so a countdown never moves under an assertion.
const TODAY: Day = Day::new(2026, 12, 12);

/// Every screen of the frozen specification, in its order, as the application declares them. The ones about
/// something that has gone are not among them.
fn every_screen() -> Vec<Route> {
    let shows_content = |fixture: &RouteFixture<Route>| fixture.screen_state() == ScreenState::Content;
    <Route as RouteTrait>::every_route().into_iter().filter(shows_content).map(|fixture| fixture.route).collect()
}

/// Mounts one screen over a fresh in-memory world at `vp`.
fn screen(route: &Route, vp: Viewport) -> Harness {
    opened(route, vp).0
}

/// The same, with the handle that says where a tap on it went.
fn opened(route: &Route, vp: Viewport) -> (Harness, App) {
    set_today(TODAY);
    begin();
    let canvas = theme_for(vp.dark_mode).surface;
    let mut held = None;
    let h = Harness::mount(vp, canvas, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            held = Some(build_screen(cx, store, route));
        });
    });
    (h, held.expect("the application's handle"))
}

/// Seven day columns cannot each be 44pt wide on a 320pt phone: the content column is 288pt, so a
/// cell is 39pt however little padding the picker keeps. The cells stay 44pt **tall** and 39pt
/// wide, which meets WCAG 2.2 AA target size (2.5.8, 24x24) while missing Apple's 44pt guidance,
/// and the journey form is the only screen in this application where that is true.
fn calendar_cell_on_a_narrow_phone(problem: &str) -> bool {
    let height = problem.split("small target 39.0x").nth(1).and_then(|rest| rest.split(|c: char| !c.is_ascii_digit() && c != '.').next());
    problem.contains("@ 320pt")
        && problem.contains("justify:seven days of 44 pt")
        && height.and_then(|height| height.parse::<f32>().ok()).is_some_and(|height| height >= 44.0)
}

#[test]
fn every_screen_fits_every_phone_in_both_appearances() {
    let mut problems = Vec::new();
    for route in every_screen() {
        for width in WIDTHS {
            for dark in [false, true] {
                let h = screen(&route, viewport(width, dark));
                let what = format!("{} @ {width}pt {}", route.title(), if dark { "dark" } else { "light" });
                problems.extend(h.audit(&what).into_iter().filter(|p| !calendar_cell_on_a_narrow_phone(p)));
            }
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn the_only_small_target_is_a_calendar_day_on_the_narrowest_phone() {
    let mut exempted = 0usize;
    for route in every_screen() {
        for width in WIDTHS {
            let h = screen(&route, viewport(width, false));
            for problem in h.audit(&format!("{} @ {width}pt light", route.title())) {
                assert!(
                    calendar_cell_on_a_narrow_phone(&problem),
                    "a violation the exemption does not cover: {problem}"
                );
                exempted += 1;
            }
        }
    }
    // Six rows of seven cells, on the one screen that has a month grid on it — counted twice,
    // because the journey form is audited both empty and filled in.
    assert_eq!(exempted, 84, "the calendar is 6 rows of 7 cells and nothing else is exempt");
}

#[test]
fn every_screen_puts_something_on_the_phone() {
    for route in every_screen() {
        let h = screen(&route, viewport(375.0, false));
        let visible_text =
            h.rt.nodes()
                .filter(|(id, n)| {
                    matches!(n.kind, WidgetKind::Text | WidgetKind::Button)
                        && n.text.as_deref().is_some_and(|t| !t.trim().is_empty())
                        && !h.hidden(*id)
                })
                .count();
        assert!(visible_text >= 3, "{} shows only {visible_text} lines of text", route.title());
        // The page for a place that has gone is four lines of text, and is no screen of its own.
        assert!(!h.shows("not in your atlas"), "{route:?} shows the page for something that has gone");
    }
}

/// Every visible line of text that is drawn shorter than it is, or past the bottom of something that
/// will not grow to hold it. `Harness::audit` looks at widths; larger type runs out of height.
fn cut_off(h: &Harness, what: &str) -> Vec<String> {
    let vp = h.rt.viewport();
    let mut measurer = MockTextMeasurer::new();
    let mut out = Vec::new();
    for (id, n) in h.rt.nodes() {
        let Some(text) = n.text.as_deref().filter(|t| n.kind == WidgetKind::Text && !t.trim().is_empty()) else {
            continue;
        };
        let Some(frame) = h.layout.frame(id).filter(|_| !h.hidden(id)) else { continue };
        let traits = scion_layout::TextTraits::parse(n.text_style.font_family.as_deref());
        let size = n.resolved_font_size(&vp) * traits.effective_font_scale(vp.font_scale);
        let (_, lines) =
            measurer.measure_with_traits(text, size, n.text_style.weight, traits, Some(frame.width + 1.0));
        if frame.height + 1.0 < lines {
            out.push(format!("{what}: {:.1}pt for {lines:.1}pt of {}", frame.height, h.label(id)));
        }
        // Up to the page's own scroller, which has room for anything.
        let mut above = n.parent;
        while let Some(node) = above.and_then(|id| h.rt.get_node(id)) {
            if node.kind == WidgetKind::ScrollView && node.layout.scroll_axis == ScrollAxis::Vertical {
                break;
            }
            let holder = above.and_then(|id| h.layout.frame(id));
            if let Some(holder) = holder.filter(|f| frame.y + frame.height > f.y + f.height + 1.0) {
                let over = frame.y + frame.height - holder.y - holder.height;
                out.push(format!("{what}: {over:.1}pt past the bottom of its {:?} :: {}", node.kind, h.label(id)));
                break;
            }
            above = node.parent;
        }
    }
    out
}

#[test]
fn text_still_fits_when_the_phone_asks_for_bigger_type() {
    let mut problems = Vec::new();
    for route in every_screen() {
        let mut vp = viewport(375.0, false);
        let small = screen(&route, vp);
        vp.font_scale = 1.5;
        let h = screen(&route, vp);
        let what = format!("{} @ fontScale 1.5", route.title());
        problems.extend(h.audit(&what).into_iter().filter(|p| !calendar_cell_on_a_narrow_phone(p)));
        problems.extend(cut_off(&small, &route.title()));
        problems.extend(cut_off(&h, &what));
        // And it is bigger type: a screen that ignored the setting would fit perfectly.
        let tallest = |h: &Harness| {
            let lines = h.rt.nodes().filter(|(id, n)| n.kind == WidgetKind::Text && !h.hidden(*id));
            let lines = lines.filter_map(|(id, n)| Some((h.layout.frame(id)?.height, n.text.clone().unwrap_or_default())));
            lines.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default()
        };
        let (large, usual) = (tallest(&h), tallest(&small));
        assert!(large.0 > usual.0, "{} does not follow the type size: {large:?} and {usual:?}", route.title());
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

/// The largest types a phone asks for, on the narrowest phone and on a usual one, as `scion verify` has them.
#[test]
fn the_largest_type_leaves_every_text_its_room() {
    let mut problems = Vec::new();
    for route in every_screen() {
        for (width, font_scale) in [(320.0, 1.5), (320.0, 2.0), (393.0, 3.1)] {
            let h = screen(&route, Viewport { font_scale, ..viewport(width, false) });
            let audit = h.audit(&format!("{} @ {width}pt {font_scale}x", route.title()));
            problems.extend(audit.into_iter().filter(|p| !calendar_cell_on_a_narrow_phone(p)));
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

/// The name of a screen, whatever it is a screen of: `City(1)` and `City(4)` are both `City`.
fn name_of(route: &Route) -> String {
    let name = format!("{route:?}");
    name.split('(').next().unwrap_or(&name).to_string()
}

/// Every place one tap on `route` leads to.
fn one_tap_from(route: &Route) -> Vec<Route> {
    let vp = viewport(375.0, false);
    // What a finger can reach: visible, and with something behind it.
    let controls = |h: &Harness| -> Vec<HandlerId> {
        h.rt.nodes()
            .filter(|(id, _)| !h.hidden(*id))
            .filter_map(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied())
            .collect()
    };
    let count = controls(&screen(route, vp)).len();
    // A tap can change the screen under the ones after it, so each gets a screen of its own.
    (0..count)
        .filter_map(|i| {
            let (mut h, app) = opened(route, vp);
            // Somewhere no control goes, so a control that goes home is seen to go there.
            let nowhere = Route::Gallery(u32::MAX);
            app.router.push(nowhere);
            let control = controls(&h)[i];
            h.rt.dispatch_event(control, EventPayload::Click);
            Some(app.router.current()).filter(|to| *to != nowhere)
        })
        .collect()
}

#[test]
fn every_screen_can_be_reached_from_another_one() {
    // A screen that builds but that nothing navigates to is not a screen of the application. So this
    // goes there: from what a launch and the dock open, by tapping everything there is to tap.
    let mut found = vec![Route::Welcome];
    found.extend(Route::tab_roots());
    let mut next = 0;
    while let Some(from) = found.get(next).copied() {
        for to in one_tap_from(&from) {
            if !found.iter().any(|seen| name_of(seen) == name_of(&to) && is_edit(seen) == is_edit(&to)) {
                found.push(to);
            }
        }
        next += 1;
    }
    for route in every_screen() {
        assert!(
            found.iter().any(|seen| name_of(seen) == name_of(&route) && is_edit(seen) == is_edit(&route)),
            "nothing in the application leads to {route:?}; it leads to {found:?}"
        );
    }
}

/// The journey form is one screen used twice, and has to be reached as both.
fn is_edit(route: &Route) -> bool {
    matches!(route, Route::JourneyForm(Some(_)))
}

#[test]
fn a_place_that_is_not_in_the_atlas_gets_a_screen_and_not_a_panic() {
    // A stale deep link, or a journey deleted on another screen, reaches these.
    for route in [
        Route::Collection(999),
        Route::Country(999),
        Route::City(999),
        Route::Attraction(999),
        Route::Gallery(999),
        Route::Map(999),
        Route::ListDetail(999),
        Route::Journey(999),
        Route::Day(999, 0),
        Route::Day(1, 99),
        Route::Checklist(999),
        Route::Budget(999),
        Route::JourneyForm(Some(999)),
        Route::AddStop(999, 0),
        Route::AddStop(1, 99),
    ] {
        let h = screen(&route, viewport(375.0, false));
        let problems = h.audit(&format!("{} missing", route.title()));
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        assert!(
            h.shows("not in your atlas"),
            "{:?} says nothing about the thing being gone: {:?}",
            route,
            h.texts()
        );
    }
}

#[test]
fn the_media_screens_run_their_media_to_the_edge_of_the_phone() {
    // Clause 7: edge-to-edge hero media that runs under the status bar. A hero inside the
    // standard page gutters is not edge to edge, and this is the check that knows the difference.
    for route in
        [Route::Country(1), Route::City(1), Route::Attraction(1), Route::Gallery(1), Route::Collection(1)]
    {
        let vp = viewport(375.0, false);
        let h = screen(&route, vp);
        let widest =
            h.rt.nodes()
                .filter(|(id, n)| n.kind == WidgetKind::Image && !h.hidden(*id))
                .filter_map(|(id, _)| h.layout.frame(id))
                .map(|f| f.width)
                .fold(0.0f32, f32::max);
        assert!(
            widest >= vp.width - 0.5,
            "{}: the widest picture is {widest:.1}pt on a {}pt phone",
            route.title(),
            vp.width
        );
        // Under the status bar, too — except the gallery, which keeps its counter up there and its
        // whole page the colour the pictures are on.
        let highest =
            h.rt.nodes()
                .filter(|(id, n)| n.kind == WidgetKind::Image && !h.hidden(*id))
                .filter_map(|(id, _)| h.layout.frame(id))
                .filter(|f| f.width >= vp.width - 0.5)
                .map(|f| f.y)
                .fold(f32::MAX, f32::min);
        assert!(
            highest <= 0.5 || route == Route::Gallery(1),
            "{}: the picture starts {highest:.1}pt down, below the status bar",
            route.title()
        );
    }
}

/// Every picture is a photograph in the package, says what is on it, and somebody is named for it.
#[test]
fn the_pictures_are_photographs_with_a_name_under_them() {
    let mut shown = std::collections::BTreeSet::new();
    for route in every_screen() {
        let h = screen(&route, viewport(375.0, false));
        for (id, n) in h.rt.nodes() {
            let Some((ImageSource::Asset(name), _)) = &n.image else { continue };
            let Some(key) = name.strip_suffix(".jpg").and_then(|path| path.rsplit('/').next()) else { continue };
            let picture = scion_travel::media::picture(key);
            assert_eq!(picture.key, key, "{route:?}: {key} is not in the table");
            if !h.rt.is_a11y_hidden(id) {
                assert_eq!(n.a11y_label.as_deref(), Some(picture.shows), "{route:?}");
            }
            shown.insert(key.to_string());
        }
    }
    assert!(shown.len() > 40, "only {} pictures in a whole application about places", shown.len());
    let credits = screen(&Route::Credits, viewport(375.0, false));
    for picture in scion_travel::media::PICTURES {
        assert!(credits.shows(&picture.credit()), "nobody is thanked for {}", picture.key);
    }
}

#[test]
fn a_drawn_plan_does_not_pass_for_a_map() {
    // Clause 11: the fallback is labelled as such in the application.
    let h = screen(&Route::Map(1), viewport(375.0, false));
    // It is the plan that is on the screen, and not an empty slot for a map no host has registered.
    assert!(h.rt.nodes().all(|(_, n)| n.kind != WidgetKind::PlatformView), "a map nothing draws is mounted");
    assert!(h.shows("A drawn plan."), "{:?}", h.texts());
    let is_pin = |n: &UiNode| n.a11y_role == A11yRole::Button && n.a11y_label.as_deref().is_some_and(|l| l.contains("pin "));
    assert_eq!(h.rt.nodes().filter(|(id, n)| !h.hidden(*id) && is_pin(n)).count(), 3, "a pin for each sight of the city");
}

#[test]
fn a_wide_window_shows_columns_and_no_stretched_phone() {
    let place = |h: &Harness, text: &str| {
        let found = h.rt.nodes().find(|(id, n)| n.text.as_deref() == Some(text) && !h.hidden(*id));
        found.and_then(|(id, _)| h.layout.frame(id)).unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", h.texts()))
    };
    let mut problems = Vec::new();
    for route in every_screen() {
        for width in [673.0, 834.0, 1194.0] {
            problems.extend(screen(&route, viewport(width, false)).audit(&format!("{} @ {width}pt", route.title())));
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
    for (route, first, second) in
        [(Route::Journey(1), "Packing", "Day by day"), (Route::City(1), "What to see", "On the map"), (Route::Traveller, "Badges", "Yours")]
    {
        let wide = screen(&route, viewport(834.0, false));
        assert!(place(&wide, second).x > place(&wide, first).x + 200.0, "{}: beside each other", route.title());
        let phone = screen(&route, viewport(393.0, false));
        assert!(place(&phone, second).y > place(&phone, first).y, "{}: below each other", route.title());
    }
}

/// At the largest type the caption of the first picture was higher than its stage, and the name of the place was cut off at the top.
#[test]
fn a_picture_is_seen_above_its_caption_at_every_type_size() {
    let mut looked_at = 0;
    for route in [Route::Discover, Route::Country(1), Route::City(1), Route::Collection(1), Route::Journeys, Route::Journey(1), Route::ListDetail(1)] {
        for (width, font_scale) in [(320.0, 1.0), (320.0, 2.0), (393.0, 1.75), (393.0, 3.1), (834.0, 2.0)] {
            let h = screen(&route, Viewport { font_scale, ..viewport(width, false) });
            // Every stage holds its picture first, and then the band with the words.
            for (id, stage) in h.rt.nodes().filter(|(id, n)| n.children.len() == 2 && !h.hidden(*id)) {
                let [picture, band] = stage.children[..] else { continue };
                let is_picture = h.rt.get_node(picture).is_some_and(|n| n.kind == WidgetKind::Image);
                let (Some(frame), Some(words)) = (h.layout.frame(id), h.layout.frame(band)) else { continue };
                if !is_picture || frame.height < 100.0 {
                    continue;
                }
                looked_at += 1;
                assert!(words.y + 0.5 >= frame.y, "{} @ {width}pt {font_scale}x: {words:?} is cut at the top of {frame:?}", route.title());
            }
        }
    }
    assert!(looked_at > 40, "{looked_at} stages");
}

#[test]
fn a_map_has_its_pins_where_they_are_in_either_direction_of_reading() {
    let pins = |direction| {
        let h = screen(&Route::Map(1), Viewport { direction, ..viewport(393.0, false) });
        let is_pin = |n: &UiNode| n.a11y_label.as_deref().is_some_and(|label| label.contains(", pin "));
        let mut at: Vec<(String, i32)> = (h.rt.nodes().filter(|(_, n)| is_pin(n)))
            .map(|(id, n)| (n.a11y_label.clone().unwrap_or_default(), h.layout.frame(id).expect("laid out").x.round() as i32))
            .collect();
        at.sort();
        at
    };
    let (left, right) = (pins(LayoutDirection::Ltr), pins(LayoutDirection::Rtl));
    assert!(left.len() > 1 && left == right, "{left:?} {right:?}");
}

/// Text that is put together for a sentence loses its capitals easily, and with them the name of a month: "Next feb 1". It depends on
/// how the phone writes a day, so both ways are tried. "may" is a word as well and is not looked for.
#[test]
fn no_screen_writes_a_month_in_lower_case() {
    use scion::scion_core::region::{DateOrder, Region, set_region};
    const MONTHS: [&str; 22] = [
        "january", "february", "march", "april", "june", "july", "august", "september", "october", "november", "december", "jan", "feb", "mar",
        "apr", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let mut wrong = Vec::new();
    for date_order in [DateOrder::DayMonthYear, DateOrder::MonthDayYear] {
        set_region(Region { date_order, ..Region::default() });
        for route in every_screen() {
            let says = screen(&route, viewport(375.0, false)).texts();
            wrong.extend(says.into_iter().filter(|text| text.split(|c: char| !c.is_alphabetic()).any(|word| MONTHS.contains(&word))));
        }
    }
    set_region(Region::default());
    assert!(wrong.is_empty(), "{wrong:#?}");
}
