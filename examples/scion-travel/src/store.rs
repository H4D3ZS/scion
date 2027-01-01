//! The one place the application's data lives, and the questions its screens ask of it.
//!
//! The whole atlas is one signal holding one `Rc<Atlas>`. A change clones it, edits the clone,
//! writes it to `scion::storage` and puts it back, so a screen bound to it re-renders and the next
//! launch opens where this one stopped. The world itself never changes; what the traveller does
//! with it — saved places, lists, journeys, checklists, the taste profile, the settings — does.

use std::path::PathBuf;
use std::rc::Rc;

use scion::prelude::*;
use scion::storage::{self, Loaded, SaveFile, StorageFault};

use crate::data::{
    Alert, Appearance, Atlas, Attraction, City, Collection, Country, Day, Document, Journey, JourneyDay,
    PlaceKind, PlaceRef, Stop, TravelList, Traveller, Units, generate,
};
use crate::domain::hours::{A_DAY, Hours, Shut};
use crate::domain::trip::{Plan, Taken, When};
use crate::domain::{alerts, discovery, saved as places, trip};

mod saved;

use saved::SavedAtlas;

/// Where the atlas is kept between launches.
const ATLAS_KEY: &str = "travel.atlas";
/// Bumped when the shape of [`Atlas`] changes in a way an old save cannot survive, which sets every
/// older save aside. A new field is not such a change: see [`saved`].
const ATLAS_VERSION: &str = "travel.version";
/// The current shape.
const VERSION: u32 = 1;
/// The id of the alert that stands for a [`StorageFault`]. It is never saved.
const FAULT_ALERT: u32 = u32::MAX;

/// A handle to the application's data: `Copy`, so a screen keeps one in a closure without
/// ceremony.
#[derive(Clone, Copy)]
pub struct Store {
    atlas: Signal<Rc<Atlas>>,
    /// Counts the changes, so a screen can be keyed on "the atlas moved" without reading it all.
    revision: Signal<u64>,
    /// Today. At midnight the screens are built again, over a store with the next day.
    pub today: Day,
    /// Where to save. `None` is no file at all.
    file: Signal<Option<Rc<SaveFile>>>,
    /// What is wrong between the atlas and the disk, if anything is.
    fault: Signal<Option<StorageFault>>,
}

/// The atlas as the disk has it, read once and before there is a runtime: the whole tree is built for one appearance, and
/// which one the traveller picked is in there.
pub struct Opened {
    document: Atlas,
    today: Day,
    file: Option<SaveFile>,
    fault: Option<StorageFault>,
    /// Nothing usable was there, so this has to be written.
    is_new: bool,
}

impl Opened {
    /// Reads the save of this app.
    ///
    /// A save that is there and cannot be used is neither found nor missing: it is kept, the app opens empty, and
    /// [`Store::storage_fault`] and the alerts say so.
    #[must_use]
    pub fn read(today: Day) -> Self {
        // A `wasm32` guest has no disk, so there is nothing to find and nothing to warn about.
        if cfg!(target_family = "wasm") { Self::fresh(today) } else { Self::read_at(today, storage::app_data_path("")) }
    }

    fn read_at(today: Day, root: impl Into<PathBuf>) -> Self {
        let file = SaveFile::new(root, ATLAS_KEY, ATLAS_VERSION, VERSION);
        let (mut document, fault, is_new) = match file.load::<SavedAtlas>() {
            Loaded::Found(saved) => (saved.open(today), None, false),
            Loaded::Missing => (generate(today), None, true),
            Loaded::Unusable(fault) => (saved::blank(today, &fault), Some(fault), true),
        };
        alerts::refresh(&mut document, today);
        Self { document, today, file: Some(file), fault, is_new }
    }

    /// What a first launch has, with no file behind it.
    fn fresh(today: Day) -> Self {
        Self { document: generate(today), today, file: None, fault: None, is_new: false }
    }

    /// The appearance the traveller picked. A first launch follows the system.
    #[must_use]
    pub fn appearance(&self) -> Appearance {
        self.document.traveller.appearance
    }
}

impl Store {
    /// Loads the saved atlas, or writes a fresh one on a first launch. See [`Opened`].
    #[must_use]
    pub fn load(cx: &UiContext<'_>, today: Day) -> Self {
        Self::open(cx, Opened::read(today))
    }

    /// A store that saves under `root` instead of the app data directory, for tests.
    #[must_use]
    pub fn at(cx: &UiContext<'_>, today: Day, root: impl Into<PathBuf>) -> Self {
        Self::open(cx, Opened::read_at(today, root))
    }

    /// The store of what was read.
    #[must_use]
    pub fn open(cx: &UiContext<'_>, opened: Opened) -> Self {
        let Opened { document, today, file, fault, is_new } = opened;
        let store = Self {
            atlas: cx.create_signal(Rc::new(document)),
            revision: Self::first_revision(cx),
            today,
            file: cx.create_signal(file.map(Rc::new)),
            fault: cx.create_signal(fault),
        };
        if is_new {
            store.save();
        }
        store.come_to_today()
    }

    /// The atlas of an application that goes on is the one it had, and what it tells may be yesterday's.
    fn come_to_today(self) -> Self {
        let mut now = (*self.atlas.get_untracked()).clone();
        alerts::refresh(&mut now, self.today);
        if self.atlas.with_untracked(|atlas| **atlas != now) {
            self.update(|_| {});
        }
        self
    }

    /// Screens are keyed on the revision, and what a screen kept while the app was away is found under its key.
    fn first_revision(cx: &UiContext<'_>) -> Signal<u64> {
        let revision = cx.create_signal(0);
        cx.restores(revision);
        revision
    }

    /// A store with no file behind it at all, for a headless layout test.
    #[must_use]
    pub fn in_memory(cx: &UiContext<'_>, today: Day) -> Self {
        Self::open(cx, Opened::fresh(today))
    }

    /// Writes the atlas out. Called for you by every change. A write that fails leaves the last good
    /// save alone, keeps the change in memory for the next one, and is told by
    /// [`Self::storage_fault`].
    pub fn save(self) {
        let Some(file) = self.file.with(Clone::clone) else { return };
        let outcome = self.atlas.with(|atlas| file.save(&**atlas));
        let before = self.storage_fault();
        let after = match outcome {
            Err(fault) => Some(fault),
            // A save that works answers one that did not. It does not bring back what was set aside.
            Ok(()) => before.clone().filter(|f| matches!(f, StorageFault::SetAside { .. })),
        };
        if after != before {
            self.fault.set(after);
        }
    }

    /// What is wrong between the atlas and the disk, if anything is. It subscribes, and its
    /// `title()` and `to_string()` are written for the traveller. Ask it after a change, before saying
    /// "Saved".
    #[must_use]
    pub fn storage_fault(self) -> Option<StorageFault> {
        self.fault.get()
    }

    /// The alert for a fault that is not part of the atlas, because it is about not saving one.
    fn fault_alert(self) -> Option<Alert> {
        self.storage_fault()
            .filter(|f| !matches!(f, StorageFault::SetAside { .. }))
            .map(|f| saved::alert(&f, FAULT_ALERT))
    }

    /// Reads the atlas without subscribing anything to it.
    #[must_use]
    pub fn snapshot(self) -> Rc<Atlas> {
        self.atlas.get()
    }

    /// Runs `read` over the atlas, subscribing whatever is being evaluated to changes.
    pub fn with<R>(self, read: impl FnOnce(&Atlas) -> R) -> R {
        self.atlas.with(|atlas| read(atlas))
    }

    /// Changes the atlas and saves it.
    ///
    /// A screen *bound* to the atlas — a `.reactive(..)` closure, a `VirtualList`, a
    /// `cx.dynamic(..)` keyed on [`Self::revision`] — follows this. A plain stack that read the
    /// atlas while it was being built does not: it keeps whatever it worked out then.
    pub fn update(self, change: impl FnOnce(&mut Atlas)) {
        let mut next = (*self.atlas.get()).clone();
        change(&mut next);
        alerts::refresh(&mut next, self.today);
        self.atlas.set(Rc::new(next));
        self.revision.update(|n| *n = n.wrapping_add(1));
        self.save();
    }

    /// Shows the application over another atlas, or with a disk that refuses, for a look at a screen in a state that is hard to
    /// bring about. Nothing is written.
    pub(crate) fn pretend(self, change: impl FnOnce(&mut Atlas), fault: Option<StorageFault>) {
        let mut next = (*self.atlas.get_untracked()).clone();
        change(&mut next);
        alerts::refresh(&mut next, self.today);
        self.atlas.set(Rc::new(next));
        self.revision.update(|n| *n = n.wrapping_add(1));
        self.fault.set(fault);
    }

    /// How many times the atlas has changed. The key a screen whose content is worked out from
    /// the atlas is rebuilt on.
    #[must_use]
    pub fn revision(self) -> u64 {
        self.revision.get()
    }

    /// Throws away everything the traveller did and writes a fresh world, keeping who they are. The
    /// copies of saves that could not be read go too, once there is an atlas to take their place: this
    /// is asked for with "this cannot be undone".
    pub fn reset(self) {
        let traveller = self.traveller();
        self.update(|atlas| *atlas = Atlas { traveller, ..generate(self.today) });
        if self.fault_alert().is_some() {
            return;
        }
        if let Some(file) = self.file.with(Clone::clone) {
            self.fault.set(file.erase_copies().err());
        }
    }

    // -- who is travelling ---------------------------------------------------------------------

    /// The traveller.
    #[must_use]
    pub fn traveller(self) -> Traveller {
        self.with(|a| a.traveller.clone())
    }

    /// Changes the traveller and saves.
    pub fn update_traveller(self, change: impl FnOnce(&mut Traveller)) {
        self.update(|a| change(&mut a.traveller));
    }

    /// The currency every figure is written in.
    #[must_use]
    pub fn currency(self) -> String {
        self.with(|a| a.traveller.currency.clone())
    }

    /// Which units distance and temperature are read in.
    #[must_use]
    pub fn units(self) -> Units {
        self.with(|a| a.traveller.units)
    }

    // -- the world -----------------------------------------------------------------------------

    /// The country with this id.
    #[must_use]
    pub fn country(self, id: u32) -> Option<Country> {
        self.with(|a| a.countries.iter().find(|c| c.id == id).cloned())
    }

    /// What a country is called, or a placeholder if it has gone.
    #[must_use]
    pub fn country_name(self, id: u32) -> String {
        self.country(id).map_or_else(|| "Somewhere".to_string(), |c| c.name)
    }

    /// Every country, in atlas order.
    #[must_use]
    pub fn countries(self) -> Vec<Country> {
        self.with(|a| a.countries.clone())
    }

    /// The city with this id.
    #[must_use]
    pub fn city(self, id: u32) -> Option<City> {
        self.with(|a| a.cities.iter().find(|c| c.id == id).cloned())
    }

    /// What a city is called, or a placeholder if it has gone.
    #[must_use]
    pub fn city_name(self, id: u32) -> String {
        self.city(id).map_or_else(|| "Somewhere".to_string(), |c| c.name)
    }

    /// The cities of one country.
    #[must_use]
    pub fn cities_of(self, country: u32) -> Vec<City> {
        self.with(|a| a.cities.iter().filter(|c| c.country == country).cloned().collect())
    }

    /// The attraction with this id.
    #[must_use]
    pub fn attraction(self, id: u32) -> Option<Attraction> {
        self.with(|a| a.attractions.iter().find(|x| x.id == id).cloned())
    }

    /// The attractions of one city, in atlas order.
    #[must_use]
    pub fn attractions_of(self, city: u32) -> Vec<Attraction> {
        self.with(|a| a.attractions.iter().filter(|x| x.city == city).cloned().collect())
    }

    /// The curated sets the discovery screen shows.
    #[must_use]
    pub fn collections(self) -> Vec<Collection> {
        self.with(|a| a.collections.clone())
    }

    /// One curated set.
    #[must_use]
    pub fn collection(self, id: u32) -> Option<Collection> {
        self.with(|a| a.collections.iter().find(|c| c.id == id).cloned())
    }

    /// The city a traveller is most likely to want next: the first one matching their interests
    /// that they have not already been to.
    #[must_use]
    pub fn feature(self) -> Option<City> {
        self.with(discovery::feature)
    }

    /// Cities whose country the traveller has not been to, which is what "somewhere new" means.
    #[must_use]
    pub fn somewhere_new(self, limit: usize) -> Vec<City> {
        self.with(|a| discovery::somewhere_new(a, limit))
    }

    /// Cities near the traveller's home region — the strip a discovery screen calls "near you".
    #[must_use]
    pub fn near_home(self, limit: usize) -> Vec<City> {
        self.with(|a| discovery::near_home(a, limit))
    }

    // -- what was searched for -----------------------------------------------------------------

    /// Remembers a search, newest first, keeping the last six.
    pub fn remember_search(self, query: &str) {
        if !query.trim().is_empty() {
            self.update(|a| discovery::remember(&mut a.recent_searches, query));
        }
    }

    /// What the traveller searched for before.
    #[must_use]
    pub fn recent_searches(self) -> Vec<String> {
        self.with(|a| a.recent_searches.clone())
    }

    // -- what the traveller saved ----------------------------------------------------------------

    /// Everything saved, in the order it was saved.
    #[must_use]
    pub fn saved(self) -> Vec<PlaceRef> {
        self.with(|a| a.saved.clone())
    }

    /// Whether this place is saved.
    #[must_use]
    pub fn is_saved(self, place: PlaceRef) -> bool {
        self.with(|a| a.saved.contains(&place))
    }

    /// Saves a place, or unsaves it if it was saved. Returns whether it is saved afterwards.
    pub fn toggle_saved(self, place: PlaceRef) -> bool {
        let mut kept = false;
        self.update(|a| kept = places::toggle(&mut a.saved, place));
        kept
    }

    /// Unsaves a place however it was reached.
    pub fn unsave(self, place: PlaceRef) {
        self.update(|a| a.saved.retain(|p| *p != place));
    }

    /// Saved places of one kind.
    #[must_use]
    pub fn saved_of(self, kind: PlaceKind) -> Vec<PlaceRef> {
        self.with(|a| a.saved.iter().filter(|p| p.kind == kind).copied().collect())
    }

    // -- the traveller's own lists ---------------------------------------------------------------

    /// Every list.
    #[must_use]
    pub fn lists(self) -> Vec<TravelList> {
        self.with(|a| a.lists.clone())
    }

    /// One list.
    #[must_use]
    pub fn list(self, id: u32) -> Option<TravelList> {
        self.with(|a| a.lists.iter().find(|l| l.id == id).cloned())
    }

    /// Starts a list and hands back its id.
    pub fn add_list(self, name: impl Into<String>) -> u32 {
        let name = name.into();
        let id = self.with(|a| a.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1);
        self.update(move |a| a.lists.push(TravelList { id, name, places: Vec::new() }));
        id
    }

    /// Renames a list.
    pub fn rename_list(self, id: u32, name: impl Into<String>) {
        let name = name.into();
        self.update(move |a| {
            if let Some(list) = a.lists.iter_mut().find(|l| l.id == id) {
                list.name = name;
            }
        });
    }

    /// Puts back a list that was thrown away by mistake, where it was.
    pub fn keep_list(self, list: TravelList) {
        self.update(|a| {
            if a.lists.iter().all(|kept| kept.id != list.id) {
                a.lists.push(list);
                a.lists.sort_by_key(|kept| kept.id);
            }
        });
    }

    /// Deletes a list and everything in it.
    pub fn delete_list(self, id: u32) {
        self.update(|a| a.lists.retain(|l| l.id != id));
    }

    /// Puts a place in a list, unless it is already in it.
    pub fn add_to_list(self, id: u32, place: PlaceRef) {
        self.update(move |a| {
            if let Some(list) = a.lists.iter_mut().find(|l| l.id == id) {
                places::file(list, place);
            }
        });
    }

    /// Takes a place out of a list.
    pub fn remove_from_list(self, id: u32, place: PlaceRef) {
        self.update(move |a| {
            if let Some(list) = a.lists.iter_mut().find(|l| l.id == id) {
                list.places.retain(|p| *p != place);
            }
        });
    }

    /// Puts a place back into a list, where it was.
    pub fn put_back_in_list(self, id: u32, place: PlaceRef, at: usize) {
        self.update(move |a| {
            if let Some(list) = a.lists.iter_mut().find(|l| l.id == id) {
                places::put_back(list, place, at);
            }
        });
    }

    /// Moves one place of a list up or down by one.
    pub fn move_in_list(self, id: u32, from: usize, delta: i32) {
        self.update(move |a| {
            if let Some(list) = a.lists.iter_mut().find(|l| l.id == id) {
                places::shift(list, from, delta);
            }
        });
    }

    // -- journeys ----------------------------------------------------------------------------

    /// Every journey: the one that is on, then the next ones, then those that are over.
    #[must_use]
    pub fn journeys(self) -> Vec<Journey> {
        let mut out = self.with(|a| a.journeys.clone());
        trip::in_order(&mut out, self.today);
        out
    }

    /// Where a journey is in time.
    #[must_use]
    pub fn when(self, journey: &Journey) -> When {
        trip::when(journey, self.today)
    }

    /// One journey.
    #[must_use]
    pub fn journey(self, id: u32) -> Option<Journey> {
        self.with(|a| a.journeys.iter().find(|j| j.id == id).cloned())
    }

    /// How many days until a journey starts; negative once it has.
    #[must_use]
    pub fn days_until(self, journey: &Journey) -> i32 {
        self.today.days_until(journey.start)
    }

    /// The journey that is on, or the next one.
    #[must_use]
    pub fn next_journey(self) -> Option<Journey> {
        self.journeys().into_iter().find(|j| !matches!(self.when(j), When::Over(_)))
    }

    /// Starts a journey and hands back its id.
    pub fn add_journey(self, name: impl Into<String>, start: Day, travellers: u32, budget: u32) -> u32 {
        let name = name.into();
        let mut id = 0;
        self.update(|a| id = trip::begin(a, name, start, travellers, budget));
        id
    }

    /// Starts the journey that a form describes, and hands back its id.
    pub fn plan_journey(self, plan: Plan) -> u32 {
        let mut id = 0;
        self.update(|a| id = trip::begin_as(a, plan));
        id
    }

    /// Changes a journey.
    pub fn update_journey(self, id: u32, change: impl FnOnce(&mut Journey)) {
        self.update(move |a| {
            if let Some(journey) = a.journeys.iter_mut().find(|j| j.id == id) {
                change(journey);
            }
        });
    }

    /// Puts back a journey that was thrown away by mistake.
    pub fn keep_journey(self, journey: Journey) {
        self.update(|a| {
            if a.journeys.iter().all(|kept| kept.id != journey.id) {
                a.journeys.push(journey);
                a.journeys.sort_by_key(|kept| kept.id);
            }
        });
    }

    /// Deletes a journey.
    pub fn delete_journey(self, id: u32) {
        self.update(|a| a.journeys.retain(|j| j.id != id));
    }

    /// One day of one journey, by its index.
    #[must_use]
    pub fn journey_day(self, journey: u32, index: usize) -> Option<JourneyDay> {
        self.journey(journey).and_then(|j| j.days.get(index).cloned())
    }

    /// Adds a stop to a day, in time order.
    pub fn add_stop(
        self,
        journey: u32,
        day: usize,
        place: PlaceRef,
        at_minute: u32,
        note: impl Into<String>,
    ) {
        let note = note.into();
        self.update_journey(journey, move |j| {
            if let Some(day) = j.days.get_mut(day) {
                trip::add_stop(day, place, at_minute, note);
            }
        });
    }

    /// How long a place takes, in minutes. A city or a country is a walk of an hour.
    #[must_use]
    pub fn length_of(self, place: PlaceRef) -> u32 {
        let sight = (place.kind == PlaceKind::Attraction).then(|| self.attraction(place.id)).flatten();
        sight.map_or(60, |sight| sight.minutes)
    }

    /// The hours a place keeps, where it keeps any.
    #[must_use]
    pub fn hours_of(self, place: PlaceRef) -> Option<Hours> {
        let sight = (place.kind == PlaceKind::Attraction).then(|| self.attraction(place.id)).flatten();
        sight.and_then(|sight| Hours::read(&sight.hours))
    }

    /// Why a stop at `place` does not fit into its hours, on that day from minute `at` on.
    #[must_use]
    pub fn shut_at(self, journey: u32, day: usize, place: PlaceRef, at: u32) -> Option<Shut> {
        let date = self.journey_day(journey, day)?.date;
        self.hours_of(place)?.shut(date, at, self.length_of(place))
    }

    /// The first time of a day at which there is time for `place`, and it is open.
    #[must_use]
    pub fn first_free(self, journey: u32, day: usize, place: Option<PlaceRef>) -> u32 {
        let (length, hours) = place.map_or((60, None), |place| (self.length_of(place), self.hours_of(place)));
        self.journey(journey).map_or(9 * 60, |journey| trip::first_free(&journey, day, length, hours, |place| self.length_of(place)))
    }

    /// What is planned already for some of the time from `at` on: its name, and when it begins and ends. `except` is the stop that
    /// moves.
    #[must_use]
    pub fn in_the_way(self, journey: u32, day: usize, at: u32, length: u32, except: Option<u32>) -> Option<(String, u32, u32)> {
        let journey = self.journey(journey)?;
        let taken = trip::in_the_way(&journey, day, at, length, except, |place| self.length_of(place))?;
        Some(self.named(taken))
    }

    /// What is not over yet when a stop begins: its name, and when it begins and ends.
    #[must_use]
    pub fn not_over_at(self, journey: u32, day: usize, stop: &Stop) -> Option<(String, u32, u32)> {
        let journey = self.journey(journey)?;
        trip::not_over_at(&journey, day, stop, |place| self.length_of(place)).map(|taken| self.named(taken))
    }

    /// Something that is planned, by its name and by the clock. Before midnight and after it are times of day like any other.
    fn named(self, taken: Taken) -> (String, u32, u32) {
        let on_the_clock = |minute: i32| minute.rem_euclid(A_DAY as i32) as u32;
        (self.describe(taken.place).0, on_the_clock(taken.from), on_the_clock(taken.until))
    }

    /// Takes a stop off a day.
    pub fn remove_stop(self, journey: u32, day: usize, stop: u32) {
        self.update_journey(journey, move |j| {
            if let Some(d) = j.days.get_mut(day) {
                d.stops.retain(|s| s.id != stop);
            }
        });
    }

    /// Moves a stop earlier or later by half an hour, keeping the day in order.
    pub fn nudge_stop(self, journey: u32, day: usize, stop: u32, minutes: i32) {
        self.update_journey(journey, move |j| {
            if let Some(day) = j.days.get_mut(day) {
                trip::nudge(day, stop, minutes);
            }
        });
    }

    /// Has a stop begin at another time of its day.
    pub fn time_stop(self, journey: u32, day: usize, stop: u32, at_minute: u32) {
        self.update_journey(journey, move |j| {
            if let Some(day) = j.days.get_mut(day) {
                trip::set_time(day, stop, at_minute);
            }
        });
    }

    /// Writes a note against a stop.
    pub fn note_stop(self, journey: u32, day: usize, stop: u32, note: impl Into<String>) {
        let note = note.into();
        self.update_journey(journey, move |j| {
            if let Some(s) = j.days.get_mut(day).and_then(|d| d.stops.iter_mut().find(|s| s.id == stop)) {
                s.note = note;
            }
        });
    }

    /// Adds a day to the end of a journey, in the city its last day ends in.
    pub fn add_day(self, journey: u32) {
        self.update_journey(journey, trip::add_day);
    }

    /// Says where a day is.
    pub fn set_day_city(self, journey: u32, index: usize, city: u32) {
        self.update_journey(journey, move |j| {
            if let Some(day) = j.days.get_mut(index) {
                day.city = city;
            }
        });
    }

    /// Takes a day out of a journey, and the days after it come one earlier. What it hands back can be put back.
    pub fn remove_day(self, journey: u32, index: usize) -> Option<JourneyDay> {
        let mut gone = None;
        self.update_journey(journey, |j| gone = trip::remove_day(j, index));
        gone
    }

    /// Puts a day back where it was.
    pub fn put_day_back(self, journey: u32, index: usize, day: JourneyDay) {
        self.update_journey(journey, move |j| trip::put_day_back(j, index, day));
    }

    /// Ticks or unticks one item of a journey's packing list.
    pub fn toggle_packed(self, journey: u32, index: usize) {
        self.update_journey(journey, move |j| {
            if let Some(item) = j.checklist.get_mut(index) {
                item.done = !item.done;
            }
        });
    }

    /// Adds something to pack.
    pub fn add_packing_item(self, journey: u32, name: impl Into<String>, group: impl Into<String>) {
        let (name, group) = (name.into(), group.into());
        self.update_journey(journey, move |j| {
            j.checklist.push(crate::data::ChecklistItem { name, group, done: false });
        });
    }

    // -- documents and alerts --------------------------------------------------------------------

    /// Every document, soonest to expire first.
    #[must_use]
    pub fn documents(self) -> Vec<Document> {
        let mut out = self.with(|a| a.documents.clone());
        out.sort_by_key(|d| d.expires.epoch_day());
        out
    }

    /// Writes a document down, under an id of its own.
    pub fn add_document(self, mut document: Document) {
        self.update(|a| {
            document.id = a.documents.iter().map(|d| d.id).max().unwrap_or(0) + 1;
            a.documents.push(document);
        });
    }

    /// Takes a document off, and hands it back.
    pub fn remove_document(self, id: u32) -> Option<Document> {
        let mut gone = None;
        self.update(|a| gone = a.documents.iter().position(|d| d.id == id).map(|index| a.documents.remove(index)));
        gone
    }

    /// Says whether the traveller has been to a country.
    pub fn set_visited(self, country: u32, has_been: bool) {
        self.update_traveller(|me| {
            me.visited.retain(|id| *id != country);
            if has_been {
                me.visited.push(country);
            }
        });
    }

    /// How many days until a document expires; negative once it has.
    #[must_use]
    pub fn days_left(self, document: &Document) -> i32 {
        self.today.days_until(document.expires)
    }

    /// Every alert, unread first.
    #[must_use]
    pub fn alerts(self) -> Vec<Alert> {
        let mut out: Vec<Alert> = self.fault_alert().into_iter().chain(self.with(|a| a.alerts.clone())).collect();
        out.sort_by_key(|a| a.read);
        out
    }

    /// How many alerts have not been read.
    #[must_use]
    pub fn unread_alerts(self) -> usize {
        self.with(|a| a.alerts.iter().filter(|x| !x.read).count())
            + usize::from(self.fault_alert().is_some())
    }

    /// Marks one alert read.
    pub fn mark_read(self, id: u32) {
        self.update(move |a| {
            if let Some(alert) = a.alerts.iter_mut().find(|x| x.id == id) {
                alert.read = true;
            }
        });
    }

    /// Dismisses an alert.
    pub fn dismiss_alert(self, id: u32) {
        self.update(|a| alerts::dismiss(a, id));
    }

    /// Marks every alert read.
    pub fn mark_all_read(self) {
        self.update(|a| {
            for alert in &mut a.alerts {
                alert.read = true;
            }
        });
    }

    // -- what a place is called, whatever kind of place it is -------------------------------------

    /// `(name, what or where it is)` for any reference into the atlas.
    #[must_use]
    pub fn describe(self, place: PlaceRef) -> (String, String) {
        let nowhere = |what: &str| ("Somewhere".to_string(), what.to_string());
        match place.kind {
            PlaceKind::Country => {
                self.country(place.id).map_or_else(|| nowhere("Country"), |c| (c.name, c.region.label().to_string()))
            }
            PlaceKind::City => {
                self.city(place.id).map_or_else(|| nowhere("City"), |c| (c.name, self.country_name(c.country)))
            }
            PlaceKind::Attraction => {
                self.attraction(place.id).map_or_else(|| nowhere("Place"), |x| (x.name, self.city_name(x.city)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Pace, PlaceKind, Region};
    use crate::domain::discovery::{Filter, cities_matching, search};
    use crate::domain::trip::pace_of;

    const TODAY: Day = Day::new(2026, 12, 12);

    fn store() -> (Runtime, Store) {
        let mut rt = Runtime::new();
        let store = rt.build(|cx| Store::in_memory(cx, TODAY));
        (rt, store)
    }

    #[test]
    fn saving_a_place_is_a_toggle_and_the_revision_follows_it() {
        let (_rt, store) = store();
        let lisbon = PlaceRef::new(PlaceKind::City, 1);
        let before = store.revision();
        assert!(!store.is_saved(lisbon), "Lisbon starts unsaved");
        assert!(store.toggle_saved(lisbon));
        assert!(store.is_saved(lisbon));
        assert!(store.revision() > before, "a change moves the revision");
        assert!(!store.toggle_saved(lisbon));
        assert!(!store.is_saved(lisbon));
    }

    #[test]
    fn a_list_can_be_started_filled_reordered_and_thrown_away() {
        let (_rt, store) = store();
        let id = store.add_list("Winter");
        store.add_to_list(id, PlaceRef::new(PlaceKind::City, 4));
        store.add_to_list(id, PlaceRef::new(PlaceKind::City, 5));
        store.add_to_list(id, PlaceRef::new(PlaceKind::City, 5));
        assert_eq!(store.list(id).expect("the list").places.len(), 2, "a place goes in once");
        store.move_in_list(id, 0, 1);
        assert_eq!(store.list(id).expect("the list").places[0].id, 5);
        store.move_in_list(id, 0, -1);
        assert_eq!(store.list(id).expect("the list").places[0].id, 5, "a move off the end does nothing");
        store.remove_from_list(id, PlaceRef::new(PlaceKind::City, 5));
        assert_eq!(store.list(id).expect("the list").places.len(), 1);
        store.rename_list(id, "Deep winter");
        assert_eq!(store.list(id).expect("the list").name, "Deep winter");
        store.delete_list(id);
        assert!(store.list(id).is_none());
    }

    #[test]
    fn a_day_of_a_journey_keeps_its_stops_in_time_order() {
        let (_rt, store) = store();
        let journey = store.journeys()[0].id;
        store.add_stop(journey, 0, PlaceRef::new(PlaceKind::Attraction, 6), 8 * 60, "early");
        let day = store.journey_day(journey, 0).expect("the day");
        assert!(day.stops.windows(2).all(|w| w[0].at_minute <= w[1].at_minute));
        assert_eq!(day.stops[0].at_minute, 8 * 60);

        let first = day.stops[0].id;
        store.nudge_stop(journey, 0, first, -600);
        assert_eq!(
            store.journey_day(journey, 0).expect("the day").stops[0].at_minute,
            0,
            "clamped at midnight"
        );
        store.note_stop(journey, 0, first, "written down");
        let stop = store
            .journey_day(journey, 0)
            .expect("the day")
            .stops
            .into_iter()
            .find(|s| s.id == first)
            .expect("the stop");
        assert_eq!(stop.note, "written down");
        store.remove_stop(journey, 0, first);
        assert!(store.journey_day(journey, 0).expect("the day").stops.iter().all(|s| s.id != first));
    }

    #[test]
    fn a_filter_narrows_and_clears_again() {
        let (_rt, store) = store();
        let all = store.with(|a| cities_matching(a, &Filter::default()));
        assert_eq!(all.len(), 24);
        assert!(!Filter::default().is_active());

        let europe = Filter { regions: vec![Region::Europe], ..Filter::default() };
        let narrowed = store.with(|a| cities_matching(a, &europe));
        assert!(!narrowed.is_empty() && narrowed.len() < all.len());
        assert_eq!(europe.count(), 1);
        for city in &narrowed {
            let country = store.country(city.country).expect("its country");
            assert_eq!(country.region, Region::Europe);
        }

        let impossible = Filter { min_days: 99, ..Filter::default() };
        assert!(store.with(|a| cities_matching(a, &impossible)).is_empty(), "a filter may match nothing");
    }

    #[test]
    fn search_spans_the_three_kinds_of_place_and_is_remembered() {
        let (_rt, store) = store();
        assert!(store.with(|a| search(a, "   ", &Filter::default())).is_empty(), "an empty query is not a search");
        let hits = store.with(|a| search(a, "lisbon", &Filter::default()));
        assert!(!hits.cities.is_empty(), "Lisbon is a city");
        assert!(!hits.attractions.is_empty(), "and has attractions named after it");
        assert!(!store.with(|a| search(a, "Portugal", &Filter::default())).countries.is_empty());

        store.remember_search("Lisbon");
        store.remember_search("lisbon");
        let recent = store.recent_searches();
        assert_eq!(recent.iter().filter(|q| q.eq_ignore_ascii_case("lisbon")).count(), 1);
        assert_eq!(recent[0], "lisbon", "the newest spelling wins");
    }

    #[test]
    fn a_journey_can_be_started_packed_and_deleted() {
        let (_rt, store) = store();
        let id = store.add_journey("Somewhere else", TODAY.plus_days(40), 2, 1_500);
        let journey = store.journey(id).expect("the journey");
        assert_eq!(journey.days.len(), 1, "a new journey starts with one day");
        assert_eq!(store.days_until(&journey), 40);

        store.add_day(id);
        assert_eq!(store.journey(id).expect("the journey").days[1].date, TODAY.plus_days(41));

        store.add_packing_item(id, "Boots", "Clothes");
        assert_eq!(store.journey(id).expect("the journey").packed(), (0, 1));
        store.toggle_packed(id, 0);
        assert_eq!(store.journey(id).expect("the journey").packed(), (1, 1));

        store.delete_journey(id);
        assert!(store.journey(id).is_none());
    }

    #[test]
    fn alerts_are_read_dismissed_and_counted() {
        let (_rt, store) = store();
        assert_eq!(store.unread_alerts(), 2);
        let first = store.alerts()[0].id;
        store.mark_read(first);
        assert_eq!(store.unread_alerts(), 1);
        store.mark_all_read();
        assert_eq!(store.unread_alerts(), 0);
        let before = store.alerts().len();
        store.dismiss_alert(first);
        assert_eq!(store.alerts().len(), before - 1);
    }

    #[test]
    fn every_kind_of_place_can_say_what_it_is() {
        let (_rt, store) = store();
        for (kind, id) in [(PlaceKind::Country, 1), (PlaceKind::City, 1), (PlaceKind::Attraction, 1)] {
            let (name, what) = store.describe(PlaceRef::new(kind, id));
            assert!(!name.is_empty() && !what.is_empty(), "{kind:?} {id}");
        }
        // A reference into nothing still has something to draw, rather than panicking.
        let (name, _) = store.describe(PlaceRef::new(PlaceKind::City, 9_999));
        assert_eq!(name, "Somewhere");
    }

    #[test]
    fn a_journey_is_paced_by_how_full_its_days_are() {
        let (_rt, store) = store();
        let coastal = store.journey(1).expect("Coastal Portugal");
        assert_eq!(pace_of(&coastal), Pace::Slow, "6 stops over 4 days is one a day");
        let id = store.add_journey("Everything", TODAY.plus_days(5), 1, 100);
        for minute in [8, 10, 12, 14, 16] {
            store.add_stop(id, 0, PlaceRef::new(PlaceKind::Attraction, 1), minute * 60, "");
        }
        assert_eq!(pace_of(&store.journey(id).expect("it")), Pace::Packed);
    }
}
