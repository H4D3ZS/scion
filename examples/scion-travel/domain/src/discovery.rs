//! Finding somewhere: what a filter lets through, and what a search turns up.

use crate::data::{
    Atlas, Attraction, Budget, City, Country, Interest, PlaceKind, PlaceRef, Region, Season,
};

/// How many attractions one search lists. Past that it is a catalogue, not an answer.
const MOST_ATTRACTIONS: usize = 40;
/// How many places are offered for a stop.
const MOST_CANDIDATES: usize = 12;

/// What discovery is narrowed to. An empty list means "do not narrow by this".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    /// Only these regions.
    pub regions: Vec<Region>,
    /// Only countries at their best in these seasons.
    pub seasons: Vec<Season>,
    /// Only countries in these budget bands.
    pub budgets: Vec<Budget>,
    /// Only places good for one of these.
    pub interests: Vec<Interest>,
    /// Only cities worth at least this many days.
    pub min_days: u32,
}

impl Filter {
    /// Whether a city, with the country it is in, passes.
    #[must_use]
    pub fn matches(&self, city: &City, country: &Country) -> bool {
        self.lets_through(city, country) && self.is_good_for(&city.interests)
    }

    /// Everything a filter asks of where a place is, which leaves what the place is good for.
    fn lets_through(&self, city: &City, country: &Country) -> bool {
        (self.regions.is_empty() || self.regions.contains(&country.region))
            && (self.seasons.is_empty() || self.seasons.contains(&country.season))
            && (self.budgets.is_empty() || self.budgets.contains(&country.budget))
            && city.ideal_days >= self.min_days
    }

    fn is_good_for(&self, interests: &[Interest]) -> bool {
        self.interests.is_empty() || self.interests.iter().any(|i| interests.contains(i))
    }

    /// Whether this filter narrows anything at all.
    #[must_use]
    pub fn is_active(&self) -> bool {
        *self != Self::default()
    }

    /// How many things it is narrowing by.
    #[must_use]
    pub fn count(&self) -> usize {
        self.regions.len()
            + self.seasons.len()
            + self.budgets.len()
            + self.interests.len()
            + usize::from(self.min_days > 0)
    }
}

/// What a search turned up, grouped the way the screen shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Countries that matched.
    pub countries: Vec<Country>,
    /// Cities that matched.
    pub cities: Vec<City>,
    /// Attractions that matched.
    pub attractions: Vec<Attraction>,
}

impl Found {
    /// Whether nothing matched.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.countries.is_empty() && self.cities.is_empty() && self.attractions.is_empty()
    }
}

/// The cities `filter` lets through, in atlas order.
#[must_use]
pub fn cities_matching(atlas: &Atlas, filter: &Filter) -> Vec<City> {
    atlas.cities.iter().filter(|city| passes(atlas, filter, city)).cloned().collect()
}

/// Everything called something like `query` that `filter` lets through.
///
/// A country passes when one of its cities does, so opening it always leads somewhere that fits. An
/// attraction is judged by what it is good for itself, and by where its city is. With nothing typed,
/// a filter is an answer on its own: the cities it lets through. With neither there is no search.
#[must_use]
pub fn search(atlas: &Atlas, query: &str, filter: &Filter) -> Found {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        let cities = if filter.is_active() { cities_matching(atlas, filter) } else { Vec::new() };
        return Found { cities, ..Found::default() };
    }
    let hit = |text: &str| text.to_lowercase().contains(&needle);
    Found {
        countries: atlas
            .countries
            .iter()
            .filter(|c| hit(&c.name) || hit(&c.tagline) || hit(c.region.label()))
            .filter(|c| {
                !filter.is_active()
                    || atlas.cities.iter().any(|city| city.country == c.id && filter.matches(city, c))
            })
            .cloned()
            .collect(),
        cities: atlas
            .cities
            .iter()
            .filter(|c| (hit(&c.name) || hit(&c.tagline)) && passes(atlas, filter, c))
            .cloned()
            .collect(),
        attractions: atlas
            .attractions
            .iter()
            // Who asks for a city wants to know what there is to see in it.
            .filter(|x| {
                let is_there = || atlas.cities.iter().any(|city| city.id == x.city && hit(&city.name));
                hit(&x.name) || hit(&x.kind) || hit(&x.tagline) || is_there()
            })
            .filter(|x| !filter.is_active() || attraction_passes(atlas, filter, x))
            .take(MOST_ATTRACTIONS)
            .cloned()
            .collect(),
    }
}

/// What to offer for a stop: what is saved until something is typed, then what it turns up. A stop
/// is somewhere to stand, so a search offers cities and attractions and not whole countries.
#[must_use]
pub fn stop_candidates(atlas: &Atlas, query: &str) -> Vec<PlaceRef> {
    if query.trim().is_empty() {
        return atlas.saved.iter().filter(|place| place.kind != PlaceKind::Country).copied().collect();
    }
    let found = search(atlas, query, &Filter::default());
    let cities = found.cities.iter().map(|c| PlaceRef::new(PlaceKind::City, c.id));
    let attractions = found.attractions.iter().map(|a| PlaceRef::new(PlaceKind::Attraction, a.id));
    cities.chain(attractions).take(MOST_CANDIDATES).collect()
}

fn country_of<'a>(atlas: &'a Atlas, city: &City) -> Option<&'a Country> {
    atlas.countries.iter().find(|k| k.id == city.country)
}

/// A city whose country is not in the atlas cannot be placed anywhere, so no filter lets it through,
/// not even an empty one.
fn passes(atlas: &Atlas, filter: &Filter, city: &City) -> bool {
    country_of(atlas, city).is_some_and(|country| filter.matches(city, country))
}

fn attraction_passes(atlas: &Atlas, filter: &Filter, attraction: &Attraction) -> bool {
    atlas.cities.iter().find(|c| c.id == attraction.city).is_some_and(|city| {
        country_of(atlas, city).is_some_and(|country| filter.lets_through(city, country))
            && filter.is_good_for(&attraction.interests)
    })
}

/// The city a traveller is most likely to want next: the first one matching their interests in a
/// country they have not been to, or else the first there is.
#[must_use]
pub fn feature(atlas: &Atlas) -> Option<City> {
    let me = &atlas.traveller;
    let suits = |c: &&City| !me.visited.contains(&c.country) && c.interests.iter().any(|i| me.interests.contains(i));
    atlas.cities.iter().find(suits).or_else(|| atlas.cities.first()).cloned()
}

/// Up to `limit` cities in countries the traveller has not been to, which is what "somewhere new" means. The one that is
/// [`feature`]d stands over them already.
#[must_use]
pub fn somewhere_new(atlas: &Atlas, limit: usize) -> Vec<City> {
    let shown = feature(atlas).map(|city| city.id);
    let is_new = |c: &&City| !atlas.traveller.visited.contains(&c.country) && Some(c.id) != shown;
    atlas.cities.iter().filter(is_new).take(limit).cloned().collect()
}

/// Up to `limit` cities in the traveller's home region.
#[must_use]
pub fn near_home(atlas: &Atlas, limit: usize) -> Vec<City> {
    let is_near = |c: &&City| atlas.countries.iter().any(|k| k.id == c.country && k.region == atlas.traveller.home);
    atlas.cities.iter().filter(is_near).take(limit).cloned().collect()
}

/// Puts `query` in front of what was searched for before, once however it is written, and forgets all but
/// the last six. An empty one is not remembered.
pub fn remember(recent: &mut Vec<String>, query: &str) {
    let query = query.trim();
    if query.is_empty() {
        return;
    }
    recent.retain(|q| !q.eq_ignore_ascii_case(query));
    recent.insert(0, query.to_string());
    recent.truncate(6);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn country(id: u32, name: &str, region: Region, season: Season, budget: Budget) -> Country {
        Country {
            id,
            name: name.into(),
            region,
            tagline: String::new(),
            summary: String::new(),
            language: String::new(),
            currency: String::new(),
            season,
            budget,
            interests: Vec::new(),
            visa: String::new(),
        }
    }

    fn city(id: u32, country: u32, name: &str, ideal_days: u32, interests: &[Interest]) -> City {
        City {
            id,
            country,
            name: name.into(),
            tagline: String::new(),
            summary: String::new(),
            warmth: 20,
            day_cost: 100,
            ideal_days,
            interests: interests.to_vec(),
        }
    }

    fn attraction(id: u32, city: u32, name: &str, interest: Interest) -> Attraction {
        Attraction {
            id,
            city,
            name: name.into(),
            kind: String::new(),
            tagline: String::new(),
            summary: String::new(),
            hours: String::new(),
            price: 0,
            minutes: 60,
            tip: String::new(),
            place: (0.0, 0.0),
            at: (0.5, 0.5),
            interests: vec![interest],
        }
    }

    /// Two countries, three cities, three attractions; and a city nobody can place.
    fn world() -> Atlas {
        Atlas {
            traveller: crate::data::Traveller::default(),
            countries: vec![
                country(1, "Norland", Region::Europe, Season::DecemberToFebruary, Budget::Lavish),
                country(2, "Sudland", Region::Africa, Season::MarchToMay, Budget::Modest),
            ],
            cities: vec![
                city(10, 1, "Frost", 2, &[Interest::Nature]),
                city(11, 1, "Harbour", 5, &[Interest::Food]),
                city(20, 2, "Dune", 3, &[Interest::Food, Interest::Rest]),
                city(90, 9, "Nowhere Harbour", 9, &[Interest::Food]),
            ],
            attractions: vec![
                attraction(100, 11, "Harbour Hill", Interest::Nature),
                attraction(101, 11, "Harbour Market", Interest::Food),
                attraction(200, 20, "Dune Market", Interest::Food),
            ],
            collections: Vec::new(),
            saved: vec![PlaceRef::new(PlaceKind::Country, 2)],
            lists: Vec::new(),
            journeys: Vec::new(),
            documents: Vec::new(),
            alerts: Vec::new(),
            dismissed: Vec::new(),
            recent_searches: Vec::new(),
        }
    }

    fn names(cities: &[City]) -> Vec<&str> {
        cities.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn each_question_narrows_on_its_own() {
        let world = world();
        let cities = |filter: Filter| {
            names(&cities_matching(&world, &filter)).into_iter().map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(cities(Filter::default()), ["Frost", "Harbour", "Dune"]);
        assert_eq!(cities(Filter { regions: vec![Region::Africa], ..Filter::default() }), ["Dune"]);
        assert_eq!(
            cities(Filter { seasons: vec![Season::DecemberToFebruary], ..Filter::default() }),
            ["Frost", "Harbour"]
        );
        assert_eq!(cities(Filter { budgets: vec![Budget::Modest], ..Filter::default() }), ["Dune"]);
        assert_eq!(
            cities(Filter { interests: vec![Interest::Food], ..Filter::default() }),
            ["Harbour", "Dune"]
        );
        assert_eq!(cities(Filter { min_days: 3, ..Filter::default() }), ["Harbour", "Dune"]);
        assert_eq!(cities(Filter { min_days: 6, ..Filter::default() }), [""; 0]);
    }

    #[test]
    fn questions_are_all_asked_and_answers_are_alternatives() {
        let world = world();
        // Either region, and food in both.
        let either = Filter {
            regions: vec![Region::Europe, Region::Africa],
            interests: vec![Interest::Food],
            ..Filter::default()
        };
        assert_eq!(names(&cities_matching(&world, &either)), ["Harbour", "Dune"]);
        // Europe *and* modest is nowhere, though each alone is somewhere.
        let both =
            Filter { regions: vec![Region::Europe], budgets: vec![Budget::Modest], ..Filter::default() };
        assert!(cities_matching(&world, &both).is_empty());
    }

    #[test]
    fn a_filter_counts_what_it_asks() {
        assert!(!Filter::default().is_active());
        let filter = Filter {
            regions: vec![Region::Europe, Region::Asia],
            interests: vec![Interest::Art],
            min_days: 4,
            ..Filter::default()
        };
        assert!(filter.is_active());
        assert_eq!(filter.count(), 4);
    }

    #[test]
    fn a_search_ignores_case_and_the_space_around_it() {
        let found = search(&world(), "  hARBOUR ", &Filter::default());
        assert_eq!(names(&found.cities), ["Harbour"], "a city with no country is not offered");
        assert_eq!(found.attractions.len(), 2);
        assert!(found.countries.is_empty());
        assert_eq!(search(&world(), "africa", &Filter::default()).countries[0].name, "Sudland");
        assert!(search(&world(), "zzz", &Filter::default()).is_empty());
    }

    #[test]
    fn a_filter_narrows_a_search_and_is_one_when_nothing_is_typed() {
        let world = world();
        assert!(search(&world, "", &Filter::default()).is_empty(), "nothing asked, nothing found");
        let africa = Filter { regions: vec![Region::Africa], ..Filter::default() };
        assert_eq!(names(&search(&world, " ", &africa).cities), ["Dune"]);
        let markets = search(&world, "market", &africa);
        assert_eq!(markets.attractions.iter().map(|a| a.id).collect::<Vec<_>>(), [200]);

        // An attraction is judged by what it is good for, not by what its city is.
        let nature = Filter { interests: vec![Interest::Nature], ..Filter::default() };
        assert_eq!(search(&world, "harbour", &nature).attractions[0].name, "Harbour Hill");
        // A country passes when somewhere in it does.
        let long = Filter { min_days: 5, ..Filter::default() };
        assert_eq!(search(&world, "land", &long).countries.len(), 1);
    }

    #[test]
    fn a_stop_is_offered_what_is_saved_until_something_is_typed() {
        let world = world();
        let mut kept = world.clone();
        kept.saved.push(PlaceRef::new(PlaceKind::City, 20));
        assert_eq!(stop_candidates(&kept, "  "), [PlaceRef::new(PlaceKind::City, 20)], "a whole country is saved as well, and is no stop");
        assert_eq!(
            stop_candidates(&world, "harbour"),
            [
                PlaceRef::new(PlaceKind::City, 11),
                PlaceRef::new(PlaceKind::Attraction, 100),
                PlaceRef::new(PlaceKind::Attraction, 101),
            ]
        );
        assert!(stop_candidates(&world, "norland").is_empty(), "a country is not a stop");

        let mut busy = world.clone();
        busy.attractions = (0..30).map(|i| attraction(i, 20, "Stall", Interest::Food)).collect();
        assert_eq!(stop_candidates(&busy, "stall").len(), 12);
    }

    #[test]
    fn somewhere_new_is_where_the_traveller_has_not_been() {
        let mut atlas = crate::data::generate(crate::data::Day::new(2026, 12, 12));
        let first = feature(&atlas).expect("a city");
        assert!(!atlas.traveller.visited.contains(&first.country));
        atlas.traveller.visited.push(first.country);
        assert_ne!(feature(&atlas).expect("another").country, first.country);
        assert!(somewhere_new(&atlas, 24).iter().all(|c| !atlas.traveller.visited.contains(&c.country)));
        assert_eq!(somewhere_new(&atlas, 2).len(), 2);
        let shown = feature(&atlas).expect("a feature").id;
        assert!(somewhere_new(&atlas, 24).iter().all(|c| c.id != shown), "it stands over them already");

        atlas.traveller.visited = atlas.countries.iter().map(|c| c.id).collect();
        assert_eq!(feature(&atlas).as_ref(), atlas.cities.first(), "someone who has been everywhere");
        assert!(somewhere_new(&atlas, 24).is_empty());
    }
}
