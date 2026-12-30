//! Every screen the application can be on, and the text each one is saved and restored as.

use scion::prelude::{Route as RouteTrait, RouteFixture, Runtime, ScreenState};
use scion::storage::StorageFault;

/// An id that names nothing in the atlas.
const GONE: u32 = u32::MAX;

/// One screen. The twenty-six of `docs/TRAVEL_LAB_SPEC.md`, in the order it lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// 1 — the full-bleed introduction a first launch opens on.
    Welcome,
    /// 2 — what the traveller is there for, how fast they move, where they start from.
    Taste,
    /// 3 — the editorial home: a feature, what is trending, the collections, near you.
    Discover,
    /// 4 — search across countries, cities and attractions.
    Search,
    /// 5 — the filter sheet, as a route so the back gesture closes it.
    Filters,
    /// 6 — one curated set.
    Collection(u32),
    /// 7 — two cities side by side.
    Compare,
    /// 8 — a country: its facts, its cities, its media.
    Country(u32),
    /// 9 — a city, under a collapsing hero.
    City(u32),
    /// 10 — one thing to go and see.
    Attraction(u32),
    /// 11 — a city's media, full screen and paged.
    Gallery(u32),
    /// 12 — a city's attractions as pins.
    Map(u32),
    /// 13 — everything saved, grouped by what it is.
    Saved,
    /// 14 — the traveller's own lists.
    Lists,
    /// 15 — one list.
    ListDetail(u32),
    /// 16 — every journey, with a countdown.
    Journeys,
    /// 17 — one journey, under a collapsing header.
    Journey(u32),
    /// 18 — one day of one journey.
    Day(u32, usize),
    /// 19 — add a stop to a day.
    AddStop(u32, usize),
    /// 20 — start a journey, or edit the one with this id.
    JourneyForm(Option<u32>),
    /// 21 — what to pack.
    Checklist(u32),
    /// 22 — planned against spent.
    Budget(u32),
    /// 23 — passports, visas and bookings.
    Documents,
    /// 24 — price alerts, document reminders and countdowns.
    Notifications,
    /// 25 — appearance, units, currency, data, about.
    Settings,
    /// 26 — who is travelling: where they have been, and what they like.
    Traveller,
    /// 27 — the photographs and who took them. It is not in the frozen list: it came with the photographs, which ask for it.
    Credits,
}

impl Route {
    /// Whether this screen begins with a picture under the status bar.
    #[must_use]
    pub const fn begins_with_a_picture(&self) -> bool {
        matches!(
            self,
            Self::Welcome
                | Self::Collection(_)
                | Self::Country(_)
                | Self::City(_)
                | Self::Attraction(_)
                | Self::Gallery(_)
                | Self::ListDetail(_)
                | Self::Journey(_)
        )
    }

    /// The five tab roots, in dock order.
    #[must_use]
    pub fn tab_roots() -> Vec<Self> {
        vec![Self::Discover, Self::Saved, Self::Journeys, Self::Traveller, Self::Search]
    }

    /// `(symbol, label)` for each tab, for the dock.
    pub const TABS: [(&'static str, &'static str); 5] = [
        ("safari", "Discover"),
        ("bookmark", "Saved"),
        ("airplane", "Journeys"),
        ("person.crop.circle", "You"),
        ("magnifyingglass", "Search"),
    ];

    /// The tab of the traveller, which has a badge while there is news.
    pub const YOU_TAB: usize = 3;
    /// The tab that searches. It stands apart on a new iPhone.
    pub const SEARCH_TAB: usize = 4;

    /// The title its bar shows.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Welcome => "Welcome".into(),
            Self::Taste => "What you are after".into(),
            Self::Discover => "Discover".into(),
            Self::Search => "Search".into(),
            Self::Filters => "Filters".into(),
            Self::Collection(_) => "Collection".into(),
            Self::Compare => "Compare".into(),
            Self::Country(_) => "Country".into(),
            Self::City(_) => "City".into(),
            Self::Attraction(_) => "Place".into(),
            Self::Gallery(_) => "Gallery".into(),
            Self::Map(_) => "Map".into(),
            Self::Saved => "Saved".into(),
            Self::Lists => "Lists".into(),
            Self::ListDetail(_) => "List".into(),
            Self::Journeys => "Journeys".into(),
            Self::Journey(_) => "Journey".into(),
            Self::Day(_, _) => "Day".into(),
            Self::AddStop(_, _) => "Add a stop".into(),
            Self::JourneyForm(id) => if id.is_some() { "Edit journey" } else { "New journey" }.into(),
            Self::Checklist(_) => "Packing".into(),
            Self::Budget(_) => "Budget".into(),
            Self::Documents => "Documents".into(),
            Self::Notifications => "Alerts".into(),
            Self::Settings => "Settings".into(),
            Self::Traveller => "You".into(),
            Self::Credits => "Photographs".into(),
        }
    }
}

impl RouteTrait for Route {
    fn route_id(&self) -> String {
        match self {
            Self::Welcome => "welcome".into(),
            Self::Taste => "taste".into(),
            Self::Discover => "discover".into(),
            Self::Search => "search".into(),
            Self::Filters => "filters".into(),
            Self::Collection(id) => format!("collection/{id}"),
            Self::Compare => "compare".into(),
            Self::Country(id) => format!("country/{id}"),
            Self::City(id) => format!("city/{id}"),
            Self::Attraction(id) => format!("attraction/{id}"),
            Self::Gallery(id) => format!("gallery/{id}"),
            Self::Map(id) => format!("map/{id}"),
            Self::Saved => "saved".into(),
            Self::Lists => "lists".into(),
            Self::ListDetail(id) => format!("list/{id}"),
            Self::Journeys => "journeys".into(),
            Self::Journey(id) => format!("journey/{id}"),
            Self::Day(journey, day) => format!("journey/{journey}/day/{day}"),
            Self::AddStop(journey, day) => format!("journey/{journey}/day/{day}/add"),
            Self::JourneyForm(None) => "journey-form".into(),
            Self::JourneyForm(Some(id)) => format!("journey-form/{id}"),
            Self::Checklist(id) => format!("journey/{id}/packing"),
            Self::Budget(id) => format!("journey/{id}/budget"),
            Self::Documents => "documents".into(),
            Self::Notifications => "alerts".into(),
            Self::Settings => "settings".into(),
            Self::Traveller => "traveller".into(),
            Self::Credits => "photographs".into(),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        let numbered = |prefix: &str| id.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
        // `journey/<id>/day/<n>`, with or without the `/add` that opens the stop picker.
        let in_a_day = |suffix: &str| -> Option<(u32, usize)> {
            let rest = id.strip_prefix("journey/")?;
            let rest = rest.strip_suffix(suffix)?;
            let (journey, day) = rest.split_once("/day/")?;
            Some((journey.parse().ok()?, day.parse().ok()?))
        };
        // `journey/<id>/<leaf>`: the screens that hang off one journey.
        let under_a_journey =
            |leaf: &str| -> Option<u32> { id.strip_prefix("journey/")?.strip_suffix(leaf)?.parse().ok() };
        match id {
            "welcome" => Some(Self::Welcome),
            "taste" => Some(Self::Taste),
            "discover" => Some(Self::Discover),
            "search" => Some(Self::Search),
            "filters" => Some(Self::Filters),
            "compare" => Some(Self::Compare),
            "saved" => Some(Self::Saved),
            "lists" => Some(Self::Lists),
            "journeys" => Some(Self::Journeys),
            "journey-form" => Some(Self::JourneyForm(None)),
            "documents" => Some(Self::Documents),
            "alerts" => Some(Self::Notifications),
            "settings" => Some(Self::Settings),
            "traveller" => Some(Self::Traveller),
            "photographs" => Some(Self::Credits),
            _ => in_a_day("/add")
                .map(|(j, d)| Self::AddStop(j, d))
                .or_else(|| in_a_day("").map(|(j, d)| Self::Day(j, d)))
                .or_else(|| under_a_journey("/packing").map(Self::Checklist))
                .or_else(|| under_a_journey("/budget").map(Self::Budget))
                .or_else(|| numbered("collection/").map(Self::Collection))
                .or_else(|| numbered("country/").map(Self::Country))
                .or_else(|| numbered("city/").map(Self::City))
                .or_else(|| numbered("attraction/").map(Self::Attraction))
                .or_else(|| numbered("gallery/").map(Self::Gallery))
                .or_else(|| numbered("map/").map(Self::Map))
                .or_else(|| numbered("list/").map(Self::ListDetail))
                .or_else(|| numbered("journey/").map(Self::Journey))
                .or_else(|| numbered("journey-form/").map(|id| Self::JourneyForm(Some(id)))),
        }
    }

    /// The screens, the journey form being one for a new journey and one for editing it, then what the screens with a parameter
    /// show when what it names has gone, then what somebody sees who has kept and planned nothing yet, and the notice that a
    /// change could not be saved. The atlas and its pictures are on the device and are there before the first frame, so no screen
    /// ever waits for them or needs a network: there is no loading and no offline state to list. The one thing that is fetched is
    /// the ground of the system's map, by the system, which shows its pins and cards without it.
    fn every_route() -> Vec<RouteFixture<Self>> {
        let gone = |route| RouteFixture::new(route).state(ScreenState::Error);
        let blank = |route| RouteFixture::new(route).state(ScreenState::Empty).prepare(nothing_kept);
        let begun = |route| RouteFixture::new(route).state(ScreenState::Empty).prepare(only_begun);
        vec![
            RouteFixture::new(Self::Welcome).signed_out(),
            RouteFixture::new(Self::Taste).signed_out(),
            Self::Discover.into(),
            Self::Search.into(),
            RouteFixture::new(Self::Filters).modal(),
            Self::Collection(1).into(),
            Self::Compare.into(),
            Self::Country(1).into(),
            Self::City(1).into(),
            Self::Attraction(1).into(),
            RouteFixture::new(Self::Gallery(1)).modal(),
            RouteFixture::new(Self::Map(1)).modal(),
            Self::Saved.into(),
            Self::Lists.into(),
            Self::ListDetail(1).into(),
            Self::Journeys.into(),
            Self::Journey(1).into(),
            Self::Day(1, 0).into(),
            RouteFixture::new(Self::AddStop(1, 0)).modal(),
            RouteFixture::new(Self::JourneyForm(None)).modal(),
            RouteFixture::new(Self::JourneyForm(Some(1))).modal(),
            Self::Checklist(1).into(),
            Self::Budget(1).into(),
            Self::Documents.into(),
            Self::Notifications.into(),
            Self::Settings.into(),
            Self::Traveller.into(),
            Self::Credits.into(),
            gone(Self::Collection(GONE)),
            gone(Self::Country(GONE)),
            gone(Self::City(GONE)),
            gone(Self::Attraction(GONE)),
            gone(Self::Gallery(GONE)),
            gone(Self::Map(GONE)),
            gone(Self::ListDetail(GONE)),
            gone(Self::Journey(GONE)),
            gone(Self::Day(1, 99)),
            gone(Self::AddStop(1, 99)),
            gone(Self::JourneyForm(Some(GONE))),
            gone(Self::Checklist(GONE)),
            gone(Self::Budget(GONE)),
            blank(Self::Discover),
            blank(Self::Search),
            blank(Self::Saved),
            blank(Self::Lists),
            blank(Self::Journeys),
            blank(Self::Documents),
            blank(Self::Notifications),
            blank(Self::Traveller),
            begun(Self::ListDetail(1)),
            begun(Self::Journey(1)),
            begun(Self::Day(1, 0)),
            begun(Self::Checklist(1)),
            begun(Self::Budget(1)),
            RouteFixture::new(Self::Notifications).state(ScreenState::Error).prepare(the_disk_is_full),
        ]
    }
}

/// The application of somebody who has just begun: a world, and nothing kept of it.
fn nothing_kept(rt: &mut Runtime) {
    crate::with_mounted(rt, |store| {
        store.pretend(
            |atlas| {
                atlas.saved.clear();
                atlas.lists.clear();
                atlas.journeys.clear();
                atlas.documents.clear();
                atlas.alerts.clear();
                atlas.recent_searches.clear();
            },
            None,
        );
    });
}

/// A list and a journey that have a name so far.
fn only_begun(rt: &mut Runtime) {
    crate::with_mounted(rt, |store| {
        store.pretend(
            |atlas| {
                for list in &mut atlas.lists {
                    list.places.clear();
                }
                for journey in &mut atlas.journeys {
                    journey.checklist.clear();
                    journey.spent.clear();
                    journey.planned.clear();
                    for day in &mut journey.days {
                        day.stops.clear();
                    }
                }
            },
            None,
        );
    });
}

/// The application on a device that has no room for its last change.
fn the_disk_is_full(rt: &mut Runtime) {
    let fault = StorageFault::NotSaved { reason: "No space left on device".into() };
    crate::with_mounted(rt, |store| store.pretend(|_| {}, Some(fault)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the frozen specification lists it. There is no wildcard, so a new screen does not compile until
    /// it has a number, and then [`every_screen_of_the_specification_is_declared`] asks for it in the list.
    const fn number(route: &Route) -> usize {
        match route {
            Route::Welcome => 1,
            Route::Taste => 2,
            Route::Discover => 3,
            Route::Search => 4,
            Route::Filters => 5,
            Route::Collection(_) => 6,
            Route::Compare => 7,
            Route::Country(_) => 8,
            Route::City(_) => 9,
            Route::Attraction(_) => 10,
            Route::Gallery(_) => 11,
            Route::Map(_) => 12,
            Route::Saved => 13,
            Route::Lists => 14,
            Route::ListDetail(_) => 15,
            Route::Journeys => 16,
            Route::Journey(_) => 17,
            Route::Day(_, _) => 18,
            Route::AddStop(_, _) => 19,
            Route::JourneyForm(_) => 20,
            Route::Checklist(_) => 21,
            Route::Budget(_) => 22,
            Route::Documents => 23,
            Route::Notifications => 24,
            Route::Settings => 25,
            Route::Traveller => 26,
            Route::Credits => 27,
        }
    }
    const SCREENS: usize = 27;

    fn every_route() -> Vec<Route> {
        <Route as RouteTrait>::every_route().into_iter().map(|fixture| fixture.route).collect()
    }

    /// Whether this is a screen that is listed already, in a state that had to be made.
    fn is_prepared(fixture: &RouteFixture<Route>) -> bool {
        fixture.screen_state() == ScreenState::Empty
            || (fixture.screen_state() == ScreenState::Error && fixture.route == Route::Notifications)
    }

    #[test]
    fn every_screen_of_the_specification_is_declared() {
        let shows_content = |fixture: &RouteFixture<Route>| fixture.screen_state() == ScreenState::Content;
        let mut numbers: Vec<usize> =
            <Route as RouteTrait>::every_route().iter().filter(|f| shows_content(f)).map(|f| number(&f.route)).collect();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers, (1..=SCREENS).collect::<Vec<_>>());
    }

    #[test]
    fn every_screen_survives_being_saved_and_restored() {
        for route in every_route() {
            let id = route.route_id();
            assert_eq!(Route::from_route_id(&id), Some(route), "{id} did not come back");
            assert!(!route.title().is_empty());
        }
        assert_eq!(Route::from_route_id("nonsense"), None);
        assert_eq!(Route::from_route_id("city/not-a-number"), None);
        assert_eq!(Route::from_route_id("journey/1/day/x"), None);
    }

    #[test]
    fn no_two_screens_share_an_address() {
        // A screen that is shown in another state is at the address it always has.
        let ids: Vec<String> =
            <Route as RouteTrait>::every_route().iter().filter(|fixture| !is_prepared(fixture)).map(|f| f.route.route_id()).collect();
        for (i, id) in ids.iter().enumerate() {
            assert!(!ids[..i].contains(id), "`{id}` twice");
        }
        // The journey form is one screen used twice (new and edit), and thirteen screens are also shown for
        // something that has gone.
        assert_eq!(ids.len(), SCREENS + 1 + 13);
        assert_eq!(<Route as RouteTrait>::every_route().len(), ids.len() + 14, "and these in another state");
        assert_eq!(Route::tab_roots().len(), Route::TABS.len());
    }
}
