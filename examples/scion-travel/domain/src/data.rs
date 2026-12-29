//! The world the application knows about, and the traveller's own things in it.
//!
//! Everything here is synthetic and written down, not fetched: twelve countries, twenty-four
//! cities and sixty attractions, plus the journeys, lists, documents and alerts a traveller
//! accumulates. A place's media plate is generated from its `seed` by the app, so the
//! same place always looks the same and no photograph of anywhere real appears in the application.

use serde::{Deserialize, Serialize};

/// A day, as a date without a time. Small enough to be `Copy`, ordered by `(y, m, d)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Day {
    /// Year.
    pub year: i32,
    /// Month, 1 to 12.
    pub month: u32,
    /// Day of the month, 1 to 31.
    pub day: u32,
}

impl Day {
    /// A day, unchecked: the data in this file is written by hand and known good.
    #[must_use]
    pub const fn new(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// Days in this day's month.
    #[must_use]
    pub const fn days_in_month(self) -> u32 {
        match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ if self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0) => 29,
            _ => 28,
        }
    }

    /// Days since 1970-01-01, by Hinnant's `days_from_civil`: arithmetic rather than a walk, so
    /// two dates a year apart cost the same as two a day apart.
    #[must_use]
    pub const fn epoch_day(self) -> i64 {
        let y = (if self.month <= 2 { self.year - 1 } else { self.year }) as i64;
        let era = (if y >= 0 { y } else { y - 399 }) / 400;
        let yoe = y - era * 400;
        let m = self.month as i64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + self.day as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The day `n` days after 1970-01-01, the inverse of [`Self::epoch_day`].
    #[must_use]
    pub const fn from_epoch_day(days: i64) -> Self {
        let z = days + 719_468;
        let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
        Self { year: (if month <= 2 { y + 1 } else { y }) as i32, month, day }
    }

    /// This day `n` days later; `n` may be negative.
    #[must_use]
    pub const fn plus_days(self, n: i64) -> Self {
        Self::from_epoch_day(self.epoch_day() + n)
    }

    /// Whole days from `self` to `other`, negative when `other` is earlier.
    #[must_use]
    pub const fn days_until(self, other: Self) -> i32 {
        (other.epoch_day() - self.epoch_day()) as i32
    }

    /// Day of the week, Monday first, so a month grid starts where a European calendar starts.
    #[must_use]
    pub const fn weekday(self) -> u32 {
        (self.epoch_day() + 3).rem_euclid(7) as u32
    }

    /// The month this day is in, as its first day.
    #[must_use]
    pub const fn first_of_month(self) -> Self {
        Self { day: 1, ..self }
    }
}

/// Where in the world a country is. Also the first filter a traveller reaches for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Region {
    /// Europe.
    Europe,
    /// Asia and the Pacific.
    Asia,
    /// Africa and the Middle East.
    Africa,
    /// The Americas.
    Americas,
    /// Oceania.
    Oceania,
}

impl Region {
    /// Every region, in the order they are offered.
    pub const ALL: [Self; 5] = [Self::Europe, Self::Asia, Self::Africa, Self::Americas, Self::Oceania];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Europe => "Europe",
            Self::Asia => "Asia & Pacific",
            Self::Africa => "Africa & Middle East",
            Self::Americas => "Americas",
            Self::Oceania => "Oceania",
        }
    }

    /// A system symbol for it.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Europe => "building.columns",
            Self::Asia => "mountain.2",
            Self::Africa => "sun.max",
            Self::Americas => "globe.americas",
            Self::Oceania => "beach.umbrella",
        }
    }
}

/// The time of year a place is at its best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Season {
    /// Spring.
    Spring,
    /// Summer.
    Summer,
    /// Autumn.
    Autumn,
    /// Winter.
    Winter,
}

impl Season {
    /// Every season.
    pub const ALL: [Self; 4] = [Self::Spring, Self::Summer, Self::Autumn, Self::Winter];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spring => "Spring",
            Self::Summer => "Summer",
            Self::Autumn => "Autumn",
            Self::Winter => "Winter",
        }
    }

    /// The months it covers, written the way a guide writes them.
    #[must_use]
    pub const fn months(self) -> &'static str {
        match self {
            Self::Spring => "March to May",
            Self::Summer => "June to August",
            Self::Autumn => "September to November",
            Self::Winter => "December to February",
        }
    }

    /// A system symbol for it.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Spring => "leaf",
            Self::Summer => "sun.max",
            Self::Autumn => "wind",
            Self::Winter => "snowflake",
        }
    }
}

/// Roughly what a day costs, in bands rather than figures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Budget {
    /// Under 60 a day.
    Shoestring,
    /// 60 to 150 a day.
    Modest,
    /// 150 to 300 a day.
    Comfortable,
    /// Over 300 a day.
    Lavish,
}

impl Budget {
    /// Every band, cheapest first.
    pub const ALL: [Self; 4] = [Self::Shoestring, Self::Modest, Self::Comfortable, Self::Lavish];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Shoestring => "Shoestring",
            Self::Modest => "Modest",
            Self::Comfortable => "Comfortable",
            Self::Lavish => "Lavish",
        }
    }

    /// What a day costs in it, in whole units of the traveller's currency.
    #[must_use]
    pub const fn per_day(self) -> u32 {
        match self {
            Self::Shoestring => 45,
            Self::Modest => 110,
            Self::Comfortable => 220,
            Self::Lavish => 420,
        }
    }
}

/// What a traveller is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interest {
    /// Museums, ruins, old towns.
    History,
    /// Mountains, forests, coast.
    Nature,
    /// What is on the plate.
    Food,
    /// Galleries, design, music.
    Art,
    /// Diving, climbing, cycling.
    Adventure,
    /// Doing very little, well.
    Rest,
}

impl Interest {
    /// Every interest, in the order they are offered.
    pub const ALL: [Self; 6] =
        [Self::History, Self::Nature, Self::Food, Self::Art, Self::Adventure, Self::Rest];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Nature => "Nature",
            Self::Food => "Food",
            Self::Art => "Art",
            Self::Adventure => "Adventure",
            Self::Rest => "Rest",
        }
    }

    /// A system symbol for it.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::History => "building.columns",
            Self::Nature => "leaf",
            Self::Food => "fork.knife",
            Self::Art => "paintpalette",
            Self::Adventure => "figure.hiking",
            Self::Rest => "bed.double",
        }
    }
}

/// A set of interests as one `Copy` number, so a screen can hold it in a plain `Signal`.
///
/// Bit `i` is `Interest::ALL[i]`. Six interests fit in six bits; a signal of a `Vec` would have to
/// be reference-counted and cloned on every tap of a chip.
#[must_use]
pub fn interest_mask(interests: &[Interest]) -> u32 {
    Interest::ALL.iter().enumerate().filter(|(_, i)| interests.contains(i)).map(|(bit, _)| 1 << bit).sum()
}

/// The interests a [`interest_mask`] stands for, in the order they are offered.
#[must_use]
pub fn interests_of(mask: u32) -> Vec<Interest> {
    Interest::ALL.iter().enumerate().filter(|(bit, _)| mask & (1 << bit) != 0).map(|(_, i)| *i).collect()
}

/// A country, as a guide describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Country {
    /// Stable id, also the media seed.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// Where it is.
    pub region: Region,
    /// One line that says why to go.
    pub tagline: String,
    /// A paragraph.
    pub summary: String,
    /// What is spoken.
    pub language: String,
    /// What is spent.
    pub currency: String,
    /// When to go.
    pub season: Season,
    /// What a day costs.
    pub budget: Budget,
    /// What it is known for.
    pub interests: Vec<Interest>,
    /// What a visitor needs, in one line.
    pub visa: String,
}

/// A city, which is what a traveller actually goes to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct City {
    /// Stable id, also the media seed.
    pub id: u32,
    /// The country it is in.
    pub country: u32,
    /// Its name.
    pub name: String,
    /// One line.
    pub tagline: String,
    /// A paragraph.
    pub summary: String,
    /// Daytime high in its best season, in Celsius.
    pub warmth: i32,
    /// Rough cost of a day there, in whole units.
    pub day_cost: u32,
    /// How many days are enough.
    pub ideal_days: u32,
    /// What it is good for.
    pub interests: Vec<Interest>,
}

/// Something to go and see.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attraction {
    /// Stable id, also the media seed.
    pub id: u32,
    /// The city it is in.
    pub city: u32,
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: String,
    /// One line.
    pub tagline: String,
    /// A paragraph.
    pub summary: String,
    /// When it is open, in one line.
    pub hours: String,
    /// What it costs to get in, in whole units; 0 is free.
    pub price: u32,
    /// How long to allow, in minutes.
    pub minutes: u32,
    /// What a guide would tell you.
    pub tip: String,
    /// Where it is on the city's map, as a fraction of the map's width and height.
    pub at: (f32, f32),
    /// What it is good for.
    pub interests: Vec<Interest>,
}

/// A curated set of places with a cover and a reason.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    /// Stable id, also the media seed.
    pub id: u32,
    /// Its title.
    pub title: String,
    /// One line about it.
    pub blurb: String,
    /// The cities in it.
    pub cities: Vec<u32>,
}

/// What kind of thing a saved place or a stop points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaceKind {
    /// A country.
    Country,
    /// A city.
    City,
    /// An attraction.
    Attraction,
}

impl PlaceKind {
    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Country => "Country",
            Self::City => "City",
            Self::Attraction => "Place",
        }
    }
}

/// A reference to something in the atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceRef {
    /// Which table it is in.
    pub kind: PlaceKind,
    /// Its id in that table.
    pub id: u32,
}

impl PlaceRef {
    /// A reference.
    #[must_use]
    pub const fn new(kind: PlaceKind, id: u32) -> Self {
        Self { kind, id }
    }
}

/// One stop of one day of a journey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// Stable id within the journey.
    pub id: u32,
    /// What is being visited.
    pub place: PlaceRef,
    /// When, as minutes from midnight.
    pub at_minute: u32,
    /// Anything the traveller wrote.
    pub note: String,
}

/// One day of a journey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JourneyDay {
    /// The date.
    pub date: Day,
    /// Where the day is spent.
    pub city: u32,
    /// Its stops, in the order they happen.
    pub stops: Vec<Stop>,
}

/// A trip, planned or taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Journey {
    /// Stable id, also the media seed.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// When it starts.
    pub start: Day,
    /// How many travellers.
    pub travellers: u32,
    /// What it is budgeted at, in whole units.
    pub budget: u32,
    /// What has been spent, by category.
    pub spent: Vec<(String, u32)>,
    /// What is planned, by category.
    pub planned: Vec<(String, u32)>,
    /// Its days.
    pub days: Vec<JourneyDay>,
    /// What to pack, and whether it is packed.
    pub checklist: Vec<ChecklistItem>,
}

impl Journey {
    /// The day it ends.
    #[must_use]
    pub fn end(&self) -> Day {
        self.days.last().map_or(self.start, |d| d.date)
    }

    /// How much of the packing is done.
    #[must_use]
    pub fn packed(&self) -> (usize, usize) {
        (self.checklist.iter().filter(|i| i.done).count(), self.checklist.len())
    }

    /// Everything spent, whatever it was spent on.
    #[must_use]
    pub fn spent_total(&self) -> u32 {
        self.spent.iter().map(|(_, v)| v).sum()
    }
}

/// One line of a packing list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChecklistItem {
    /// What it is.
    pub name: String,
    /// Which group it belongs to.
    pub group: String,
    /// Whether it is packed.
    pub done: bool,
}

/// A list the traveller made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TravelList {
    /// Stable id, also the media seed.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// What is in it, in the traveller's own order.
    pub places: Vec<PlaceRef>,
}

/// A passport, a visa or a booking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// Stable id.
    pub id: u32,
    /// Its title.
    pub title: String,
    /// What kind of document it is.
    pub kind: String,
    /// Its reference number, synthetic.
    pub reference: String,
    /// When it stops being valid.
    pub expires: Day,
}

/// Something the application wants to tell the traveller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    /// Stable id.
    pub id: u32,
    /// Which group it belongs to.
    pub group: String,
    /// Its headline.
    pub title: String,
    /// Its detail.
    pub detail: String,
    /// Whether it has been read.
    pub read: bool,
}

/// How fast a traveller likes to move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pace {
    /// One place, properly.
    Slow,
    /// A few places, unhurried.
    Steady,
    /// As much as fits.
    Packed,
}

impl Pace {
    /// Every pace.
    pub const ALL: [Self; 3] = [Self::Slow, Self::Steady, Self::Packed];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Slow => "Slow",
            Self::Steady => "Steady",
            Self::Packed => "Packed",
        }
    }

    /// How many stops a day it implies.
    #[must_use]
    pub const fn stops_a_day(self) -> u32 {
        match self {
            Self::Slow => 2,
            Self::Steady => 3,
            Self::Packed => 5,
        }
    }
}

/// Which appearance the traveller picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    /// Whatever the system says.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl Appearance {
    /// Every choice, in the order they are offered.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// Distance and temperature the way the traveller reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Units {
    /// Kilometres and Celsius.
    #[default]
    Metric,
    /// Miles and Fahrenheit.
    Imperial,
}

impl Units {
    /// Both.
    pub const ALL: [Self; 2] = [Self::Metric, Self::Imperial];

    /// Its name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Metric => "Metric",
            Self::Imperial => "Imperial",
        }
    }
}

/// Who is travelling, and how they like it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Traveller {
    /// Their name.
    pub name: String,
    /// What they are there for.
    pub interests: Vec<Interest>,
    /// How fast they move.
    pub pace: Pace,
    /// Where they start from.
    pub home: Region,
    /// Countries they have been to.
    pub visited: Vec<u32>,
    /// Which appearance they picked.
    pub appearance: Appearance,
    /// Which units they read.
    pub units: Units,
    /// The currency every figure is shown in.
    pub currency: String,
    /// Whether the introduction has been done.
    pub onboarded: bool,
}

impl Default for Traveller {
    fn default() -> Self {
        Self {
            name: String::new(),
            interests: Vec::new(),
            pace: Pace::Steady,
            home: Region::Asia,
            visited: Vec::new(),
            appearance: Appearance::System,
            units: Units::Metric,
            currency: "USD".to_string(),
            onboarded: false,
        }
    }
}

/// Everything the application knows: the world, and the traveller's own things in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Atlas {
    /// Who is travelling.
    pub traveller: Traveller,
    /// The world's countries.
    pub countries: Vec<Country>,
    /// Its cities.
    pub cities: Vec<City>,
    /// Its attractions.
    pub attractions: Vec<Attraction>,
    /// The curated sets on the discovery screen.
    pub collections: Vec<Collection>,
    /// What has been saved.
    pub saved: Vec<PlaceRef>,
    /// The traveller's own lists.
    pub lists: Vec<TravelList>,
    /// Their journeys.
    pub journeys: Vec<Journey>,
    /// Their documents.
    pub documents: Vec<Document>,
    /// What the application wants to tell them.
    pub alerts: Vec<Alert>,
    /// What has been searched for before, newest first.
    pub recent_searches: Vec<String>,
}

/// The whole world, written down. Twelve countries, two cities each, and attractions under those.
#[must_use]
pub fn generate(today: Day) -> Atlas {
    let countries = countries();
    let cities = cities();
    let attractions = attractions(&cities);
    let collections = vec![
        Collection {
            id: 1,
            title: "Coastal escapes".into(),
            blurb: "Salt air, slow mornings and somewhere to swim before breakfast.".into(),
            cities: vec![3, 7, 11, 19, 23],
        },
        Collection {
            id: 2,
            title: "Old stones".into(),
            blurb: "Cities that have been cities for a very long time.".into(),
            cities: vec![1, 5, 9, 13, 21],
        },
        Collection {
            id: 3,
            title: "Where the food is".into(),
            blurb: "Go hungry. Stay hungry. Come back heavier.".into(),
            cities: vec![2, 6, 10, 14, 18],
        },
        Collection {
            id: 4,
            title: "High and quiet".into(),
            blurb: "Thin air, long views, and nobody on the path.".into(),
            cities: vec![4, 8, 12, 16, 24],
        },
    ];

    let saved = vec![
        PlaceRef::new(PlaceKind::City, 3),
        PlaceRef::new(PlaceKind::City, 9),
        PlaceRef::new(PlaceKind::Country, 2),
        PlaceRef::new(PlaceKind::Attraction, 7),
        PlaceRef::new(PlaceKind::Attraction, 22),
    ];

    let lists = vec![
        TravelList {
            id: 1,
            name: "Someday".into(),
            places: vec![
                PlaceRef::new(PlaceKind::City, 11),
                PlaceRef::new(PlaceKind::City, 16),
                PlaceRef::new(PlaceKind::Attraction, 31),
            ],
        },
        TravelList {
            id: 2,
            name: "Next spring".into(),
            places: vec![PlaceRef::new(PlaceKind::City, 5), PlaceRef::new(PlaceKind::Attraction, 12)],
        },
    ];

    let journeys = journeys(today);

    let documents = vec![
        Document {
            id: 1,
            title: "Passport".into(),
            kind: "Identity".into(),
            reference: "P-4417 9920".into(),
            expires: Day::new(today.year + 2, 4, 18),
        },
        Document {
            id: 2,
            title: "Schengen visa".into(),
            kind: "Visa".into(),
            reference: "SV-2026-88412".into(),
            expires: today.plus_days(96),
        },
        Document {
            id: 3,
            title: "Travel insurance".into(),
            kind: "Cover".into(),
            reference: "INS-7781-C".into(),
            expires: today.plus_days(41),
        },
        Document {
            id: 4,
            title: "Flight to Lisbon".into(),
            kind: "Booking".into(),
            reference: "TP-9921 · 06:45".into(),
            expires: today.plus_days(23),
        },
    ];

    let alerts = vec![
        Alert {
            id: 1,
            group: "Prices".into(),
            title: "Lisbon in April is cheaper than it was".into(),
            detail: "Flights for your saved dates have come down by about a fifth.".into(),
            read: false,
        },
        Alert {
            id: 2,
            group: "Documents".into(),
            title: "Travel insurance expires in 41 days".into(),
            detail: "It covers the trip to Lisbon, and nothing after it.".into(),
            read: false,
        },
        Alert {
            id: 3,
            group: "Journeys".into(),
            title: "Coastal Portugal starts in 23 days".into(),
            detail: "Three of the eleven things on your packing list are done.".into(),
            read: true,
        },
        Alert {
            id: 4,
            group: "Prices".into(),
            title: "A room in Kyoto for the cherry blossom".into(),
            detail: "Your saved dates are nearly full. Rooms are going.".into(),
            read: true,
        },
    ];

    Atlas {
        traveller: Traveller {
            name: "Alex Rivera".into(),
            interests: vec![Interest::Food, Interest::History, Interest::Nature],
            pace: Pace::Steady,
            home: Region::Asia,
            visited: vec![1, 2, 5, 8],
            appearance: Appearance::System,
            units: Units::Metric,
            currency: "USD".to_string(),
            onboarded: false,
        },
        countries,
        cities,
        attractions,
        collections,
        saved,
        lists,
        journeys,
        documents,
        alerts,
        recent_searches: vec!["Kyoto".into(), "coast".into(), "Lisbon".into()],
    }
}

/// One row of the country fixture: `(name, region, capital, blurb, when, season, budget,
/// interests, currency)`.
type CountryRow = (
    &'static str,
    Region,
    &'static str,
    &'static str,
    &'static str,
    Season,
    Budget,
    &'static [Interest],
    &'static str,
);

/// One row of the city fixture: `(name, country, line, temperature, days, cost, interests)`.
type CityRow = (&'static str, u32, &'static str, i32, u32, u32, &'static [Interest]);

fn countries() -> Vec<Country> {
    use Budget::{Comfortable, Modest, Shoestring};
    use Interest::{Adventure, Art, Food, History, Nature, Rest};
    use Region::{Africa, Americas, Asia, Europe, Oceania};
    use Season::{Autumn, Spring, Summer, Winter};
    let rows: [CountryRow; 12] = [
        (
            "Portugal",
            Europe,
            "Atlantic light and tiled streets",
            "Portuguese",
            "EUR",
            Spring,
            Modest,
            &[Food, History, Rest],
            "Visa-free for 90 days in any 180.",
        ),
        (
            "Japan",
            Asia,
            "Precision, and then a forest",
            "Japanese",
            "JPY",
            Spring,
            Comfortable,
            &[Food, History, Nature],
            "Visa-free for 90 days for most passports.",
        ),
        (
            "Morocco",
            Africa,
            "Mountains behind the market",
            "Arabic",
            "MAD",
            Autumn,
            Shoestring,
            &[History, Adventure, Food],
            "Visa-free for 90 days for most passports.",
        ),
        (
            "Peru",
            Americas,
            "Altitude, and what people built up there",
            "Spanish",
            "PEN",
            Winter,
            Shoestring,
            &[History, Adventure, Nature],
            "Visa-free for 183 days for most passports.",
        ),
        (
            "Italy",
            Europe,
            "Too much to see, which is the point",
            "Italian",
            "EUR",
            Autumn,
            Comfortable,
            &[Art, Food, History],
            "Visa-free for 90 days in any 180.",
        ),
        (
            "Vietnam",
            Asia,
            "Breakfast is the best meal",
            "Vietnamese",
            "VND",
            Spring,
            Shoestring,
            &[Food, Nature, Adventure],
            "E-visa, 90 days, applied for online.",
        ),
        (
            "Greece",
            Europe,
            "Islands, and the stones between them",
            "Greek",
            "EUR",
            Summer,
            Modest,
            &[History, Rest, Food],
            "Visa-free for 90 days in any 180.",
        ),
        (
            "Nepal",
            Asia,
            "The walk is the destination",
            "Nepali",
            "NPR",
            Autumn,
            Shoestring,
            &[Adventure, Nature, History],
            "Visa on arrival, 30 days.",
        ),
        (
            "Mexico",
            Americas,
            "Colour, and a very long lunch",
            "Spanish",
            "MXN",
            Winter,
            Modest,
            &[Food, History, Art],
            "Visa-free for 180 days for most passports.",
        ),
        (
            "New Zealand",
            Oceania,
            "Empty roads and wet green hills",
            "English",
            "NZD",
            Summer,
            Comfortable,
            &[Nature, Adventure, Rest],
            "NZeTA required, 90 days.",
        ),
        (
            "Iceland",
            Europe,
            "Weather as an attraction",
            "Icelandic",
            "ISK",
            Summer,
            Comfortable,
            &[Nature, Adventure, Rest],
            "Visa-free for 90 days in any 180.",
        ),
        (
            "Jordan",
            Africa,
            "A desert with a door carved into it",
            "Arabic",
            "JOD",
            Spring,
            Modest,
            &[History, Adventure, Rest],
            "Jordan Pass includes the visa.",
        ),
    ];
    rows.iter()
        .enumerate()
        .map(|(i, (name, region, tagline, language, currency, season, budget, interests, visa))| Country {
            id: i as u32 + 1,
            name: (*name).into(),
            region: *region,
            tagline: (*tagline).into(),
            summary: format!(
                "{name} is at its best in {}. Expect {} days of {} and about {} a day at the pace most people keep.",
                season.label().to_lowercase(),
                7 + i % 5,
                tagline.to_lowercase(),
                budget.per_day()
            ),
            language: (*language).into(),
            currency: (*currency).into(),
            season: *season,
            budget: *budget,
            interests: interests.to_vec(),
            visa: (*visa).into(),
        })
        .collect()
}

fn cities() -> Vec<City> {
    use Interest::{Adventure, Art, Food, History, Nature, Rest};
    let rows: [CityRow; 24] = [
        ("Lisbon", 1, "Seven hills and a river that acts like a sea", 24, 95, 4, &[Food, History, Art]),
        ("Porto", 1, "Granite, port and a bridge worth the walk", 22, 80, 3, &[Food, History, Rest]),
        ("Lagos", 1, "Cliffs with stairs cut into them", 26, 105, 3, &[Rest, Nature, Food]),
        ("Kyoto", 2, "A city that keeps its own calendar", 21, 160, 5, &[History, Food, Nature]),
        ("Tokyo", 2, "Every neighbourhood is a different city", 23, 190, 6, &[Food, Art, History]),
        ("Osaka", 2, "Eat standing up, apologise to nobody", 24, 150, 3, &[Food, Art, Rest]),
        ("Marrakesh", 3, "Noise, then a courtyard with no noise in it", 28, 60, 3, &[History, Food, Art]),
        ("Chefchaouen", 3, "Blue, up a hill", 25, 45, 2, &[Rest, Nature, History]),
        ("Cusco", 4, "Inca walls holding up colonial ones", 19, 70, 4, &[History, Adventure, Food]),
        ("Lima", 4, "The best food on the continent, arguably", 22, 85, 3, &[Food, Art, History]),
        ("Amalfi", 5, "A road that should not exist", 25, 210, 3, &[Rest, Food, Nature]),
        ("Florence", 5, "A gallery that happens to have streets", 24, 170, 4, &[Art, History, Food]),
        ("Hanoi", 6, "Old quarter, new motorbikes, same soup", 27, 45, 3, &[Food, History, Art]),
        ("Hoi An", 6, "Lanterns, tailors and a quiet beach", 29, 50, 3, &[Food, Rest, History]),
        ("Athens", 7, "Marble above a very modern city", 29, 95, 3, &[History, Food, Art]),
        ("Santorini", 7, "A volcano people honeymoon on", 27, 180, 3, &[Rest, Nature, Food]),
        ("Pokhara", 8, "Where the walk starts, and ends", 24, 40, 3, &[Adventure, Nature, Rest]),
        ("Kathmandu", 8, "Temples with traffic around them", 25, 45, 3, &[History, Food, Art]),
        ("Oaxaca", 9, "Mole, mezcal, and a market with no end", 26, 70, 4, &[Food, Art, History]),
        ("Tulum", 9, "Ruins with the sea behind them", 30, 140, 3, &[Rest, History, Nature]),
        (
            "Queenstown",
            10,
            "Adrenaline, with mountains for a backdrop",
            22,
            190,
            4,
            &[Adventure, Nature, Rest],
        ),
        ("Wellington", 10, "Wind, coffee and very good museums", 18, 150, 3, &[Art, Food, Nature]),
        ("Reykjavik", 11, "A small city and a vast island", 13, 220, 3, &[Nature, Adventure, Food]),
        ("Petra", 12, "An entire city cut from rock", 27, 110, 2, &[History, Adventure, Rest]),
    ];
    rows.iter()
        .enumerate()
        .map(|(i, (name, country, tagline, warmth, cost, days, interests))| City {
            id: i as u32 + 1,
            country: *country,
            name: (*name).into(),
            tagline: (*tagline).into(),
            summary: format!(
                "{tagline}. {days} days is about right for {name}; {} is what a day costs without trying hard, and the walk between anywhere worth seeing is short.",
                cost
            ),
            warmth: *warmth,
            day_cost: *cost,
            ideal_days: *days,
            interests: interests.to_vec(),
        })
        .collect()
}

fn attractions(cities: &[City]) -> Vec<Attraction> {
    use Interest::{Adventure, Art, Food, History, Nature, Rest};
    // Three per city: something to see, something to eat, something to walk.
    const KINDS: [(&str, &str, Interest, u32, u32); 3] = [
        ("Landmark", "the one thing everybody comes for", History, 18, 90),
        ("Market", "where the city eats", Food, 0, 75),
        ("Viewpoint", "the walk that earns the view", Nature, 0, 120),
    ];
    let mut out = Vec::new();
    for city in cities {
        for (k, (kind, blurb, interest, price, minutes)) in KINDS.iter().enumerate() {
            let id = out.len() as u32 + 1;
            let name = match k {
                0 => format!("Old {}", city.name),
                1 => format!("{} Market", city.name),
                _ => format!("{} Hill", city.name),
            };
            let extra = match k {
                0 => Art,
                1 => Rest,
                _ => Adventure,
            };
            out.push(Attraction {
                id,
                city: city.id,
                name,
                kind: (*kind).to_string(),
                tagline: (*blurb).to_string(),
                summary: format!(
                    "In {}, this is {blurb}. Allow {} minutes; it is busiest in the middle of the day and quietest within an hour of opening.",
                    city.name, minutes
                ),
                hours: if k == 1 { "06:00 – 14:00, closed Mondays".into() } else { "09:00 – 18:00, daily".into() },
                price: *price,
                minutes: *minutes,
                tip: match k {
                    0 => "Go first thing. The queue triples by eleven.".into(),
                    1 => "Eat where the staff of the other stalls are eating.".into(),
                    _ => "The last ten minutes are the steep part. It is worth it.".into(),
                },
                at: (0.18 + 0.3 * (k as f32), 0.26 + 0.19 * ((city.id % 3) as f32) + 0.12 * (k as f32)),
                interests: vec![*interest, extra],
            });
        }
    }
    out
}

/// A packing list, written as `(what, which group, packed already)`.
fn pack(items: &[(&str, &str, bool)]) -> Vec<ChecklistItem> {
    items
        .iter()
        .map(|(name, group, done)| ChecklistItem {
            name: (*name).into(),
            group: (*group).into(),
            done: *done,
        })
        .collect()
}

/// One day of a journey, written as `(id, what kind of place, its id, minute of the day, note)`.
fn day(date: Day, city: u32, stops: &[(u32, PlaceKind, u32, u32, &str)]) -> JourneyDay {
    JourneyDay {
        date,
        city,
        stops: stops
            .iter()
            .map(|(id, kind, place, at, note)| Stop {
                id: *id,
                place: PlaceRef::new(*kind, *place),
                at_minute: *at,
                note: (*note).into(),
            })
            .collect(),
    }
}

fn journeys(today: Day) -> Vec<Journey> {
    vec![
        Journey {
            id: 1,
            name: "Coastal Portugal".into(),
            start: today.plus_days(23),
            travellers: 2,
            budget: 2_400,
            spent: vec![("Flights".into(), 710), ("Stays".into(), 480), ("Food".into(), 95)],
            planned: vec![
                ("Flights".into(), 740),
                ("Stays".into(), 820),
                ("Food".into(), 520),
                ("Getting about".into(), 180),
                ("Seeing things".into(), 140),
            ],
            days: vec![
                day(
                    today.plus_days(23),
                    1,
                    &[
                        (1, PlaceKind::Attraction, 1, 9 * 60, "Before the queue."),
                        (2, PlaceKind::Attraction, 2, 12 * 60 + 30, "Lunch here."),
                        (3, PlaceKind::Attraction, 3, 17 * 60, "Sunset from the top."),
                    ],
                ),
                day(today.plus_days(24), 1, &[(4, PlaceKind::City, 1, 10 * 60, "A day with no plan in it.")]),
                day(
                    today.plus_days(25),
                    2,
                    &[
                        (5, PlaceKind::Attraction, 4, 9 * 60 + 30, "Train at 07:40."),
                        (6, PlaceKind::Attraction, 5, 13 * 60, ""),
                    ],
                ),
                day(
                    today.plus_days(26),
                    3,
                    &[(7, PlaceKind::Attraction, 9, 11 * 60, "Swim first, walk after.")],
                ),
            ],
            checklist: pack(&[
                ("Passport", "Documents", true),
                ("Insurance printout", "Documents", true),
                ("Adapter", "Kit", true),
                ("Walking shoes", "Clothes", false),
                ("Swim things", "Clothes", false),
                ("Rain shell", "Clothes", false),
                ("Charger", "Kit", false),
                ("Camera battery", "Kit", false),
                ("Sun cream", "Health", false),
                ("Plasters", "Health", false),
                ("Offline maps", "Kit", false),
            ]),
        },
        Journey {
            id: 2,
            name: "Kyoto in blossom".into(),
            start: today.plus_days(118),
            travellers: 1,
            budget: 3_100,
            spent: vec![("Flights".into(), 0)],
            planned: vec![
                ("Flights".into(), 980),
                ("Stays".into(), 1_100),
                ("Food".into(), 640),
                ("Getting about".into(), 260),
                ("Seeing things".into(), 120),
            ],
            days: vec![
                day(
                    today.plus_days(118),
                    4,
                    &[
                        (1, PlaceKind::Attraction, 10, 8 * 60, "Early. Very early."),
                        (2, PlaceKind::Attraction, 11, 12 * 60, ""),
                    ],
                ),
                day(today.plus_days(119), 4, &[(3, PlaceKind::Attraction, 12, 15 * 60, "")]),
                day(today.plus_days(120), 5, &[(4, PlaceKind::City, 5, 10 * 60, "Move hotels.")]),
            ],
            checklist: pack(&[
                ("Passport", "Documents", true),
                ("Rail pass", "Documents", false),
                ("Pocket wifi", "Kit", false),
                ("Layers", "Clothes", false),
            ]),
        },
        Journey {
            id: 3,
            name: "Andes, slowly".into(),
            start: today.plus_days(214),
            travellers: 2,
            budget: 2_000,
            spent: Vec::new(),
            planned: vec![
                ("Flights".into(), 860),
                ("Stays".into(), 420),
                ("Food".into(), 380),
                ("Getting about".into(), 220),
                ("Seeing things".into(), 120),
            ],
            days: vec![day(
                today.plus_days(214),
                9,
                &[(1, PlaceKind::Attraction, 25, 9 * 60, "Altitude day. Do nothing.")],
            )],
            checklist: pack(&[("Passport", "Documents", true), ("Altitude tablets", "Health", false)]),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Day = Day::new(2026, 12, 12);

    #[test]
    fn a_day_can_count_forward_and_back() {
        let d = Day::new(2026, 12, 30);
        assert_eq!(d.plus_days(3), Day::new(2027, 1, 2));
        assert_eq!(Day::new(2024, 2, 28).plus_days(1), Day::new(2024, 2, 29), "a leap year has the day");
        assert_eq!(Day::new(2026, 2, 28).plus_days(1), Day::new(2026, 3, 1), "and a common year does not");
        assert_eq!(TODAY.days_until(TODAY.plus_days(23)), 23);
        assert_eq!(TODAY.plus_days(23).days_until(TODAY), -23);
    }

    #[test]
    fn the_world_is_consistent_with_itself() {
        let atlas = generate(TODAY);
        assert_eq!(atlas.countries.len(), 12);
        assert_eq!(atlas.cities.len(), 24);
        assert_eq!(atlas.attractions.len(), 72);
        for city in &atlas.cities {
            assert!(atlas.countries.iter().any(|c| c.id == city.country), "{} has a country", city.name);
        }
        for attraction in &atlas.attractions {
            assert!(atlas.cities.iter().any(|c| c.id == attraction.city), "{} has a city", attraction.name);
        }
        for collection in &atlas.collections {
            for id in &collection.cities {
                assert!(atlas.cities.iter().any(|c| c.id == *id), "{} points at city {id}", collection.title);
            }
        }
        // Every attraction sits inside its map, with room for the pin itself.
        for a in &atlas.attractions {
            assert!(
                (0.05..=0.95).contains(&a.at.0) && (0.05..=0.95).contains(&a.at.1),
                "{} at {:?}",
                a.name,
                a.at
            );
        }
    }

    #[test]
    fn a_journey_knows_its_own_shape() {
        let atlas = generate(TODAY);
        let trip = &atlas.journeys[0];
        assert_eq!(trip.start, TODAY.plus_days(23));
        assert_eq!(trip.end(), TODAY.plus_days(26));
        assert_eq!(trip.packed(), (3, 11));
        assert_eq!(trip.spent_total(), 1_285);
        assert!(trip.spent_total() < trip.budget, "there is budget left");
        for day in &trip.days {
            assert!(atlas.cities.iter().any(|c| c.id == day.city));
            assert!(day.stops.windows(2).all(|w| w[0].at_minute <= w[1].at_minute), "stops are in order");
        }
    }
}
