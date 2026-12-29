//! The atlas as it may be found on the disk, which is not always the shape it has now.

use scion::storage::StorageFault;
use serde::Deserialize;

use crate::data::{
    Alert, Atlas, Attraction, City, Collection, Country, Day, Document, Journey, PlaceRef, TravelList, Traveller,
    generate,
};

use crate::domain::trip::reschedule;

/// A saved [`Atlas`].
///
/// **A field added to `Atlas` goes here with `#[serde(default)]`**, and [`Self::open`] does not
/// compile until it does. Without the default, every atlas saved before the field existed is set
/// aside as unreadable. The same goes for a field added to anything inside it. A field with no
/// default is one every save has always had, so a save without it is damaged and is not guessed at.
#[derive(Deserialize)]
pub(super) struct SavedAtlas {
    pub(super) traveller: Traveller,
    saved: Vec<PlaceRef>,
    lists: Vec<TravelList>,
    journeys: Vec<Journey>,
    documents: Vec<Document>,
    #[serde(default)]
    alerts: Vec<Alert>,
    #[serde(default)]
    recent_searches: Vec<String>,
    // The world is the application's own, so a part that is missing is filled in from it.
    #[serde(default)]
    countries: Option<Vec<Country>>,
    #[serde(default)]
    cities: Option<Vec<City>>,
    #[serde(default)]
    attractions: Option<Vec<Attraction>>,
    #[serde(default)]
    collections: Option<Vec<Collection>>,
}

impl SavedAtlas {
    /// The atlas it holds, in the shape the application uses now.
    pub(super) fn open(mut self, today: Day) -> Atlas {
        // The journey form used to move a journey's start and leave its days where they were, and what
        // it left behind is in saves.
        for journey in &mut self.journeys {
            let start = journey.start;
            reschedule(journey, start);
        }
        Atlas {
            traveller: self.traveller,
            countries: self.countries.unwrap_or_else(|| generate(today).countries),
            cities: self.cities.unwrap_or_else(|| generate(today).cities),
            attractions: self.attractions.unwrap_or_else(|| generate(today).attractions),
            collections: self.collections.unwrap_or_else(|| generate(today).collections),
            saved: self.saved,
            lists: self.lists,
            journeys: self.journeys,
            documents: self.documents,
            alerts: self.alerts,
            recent_searches: self.recent_searches,
        }
    }
}

/// What the application opens on when there is a save it cannot use: the world, nobody's things
/// in it, and the reason. Generated journeys would be somebody else's under the traveller's name.
pub(super) fn blank(today: Day, fault: &StorageFault) -> Atlas {
    let alerts = match fault {
        // Part of the atlas, so it is still there after the next launch.
        StorageFault::SetAside { .. } => vec![alert(fault, 1)],
        _ => Vec::new(),
    };
    Atlas {
        traveller: Traveller::default(),
        saved: Vec::new(),
        lists: Vec::new(),
        journeys: Vec::new(),
        documents: Vec::new(),
        alerts,
        recent_searches: Vec::new(),
        ..generate(today)
    }
}

/// `fault`, as a line in the notification centre.
pub(super) fn alert(fault: &StorageFault, id: u32) -> Alert {
    Alert { id, group: "Storage".into(), title: fault.title().to_string(), detail: fault.to_string(), read: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journey_saved_with_its_days_left_behind_is_put_right() {
        let today = Day::new(2026, 12, 12);
        let Atlas { traveller, saved, lists, mut journeys, documents, alerts, recent_searches, .. } =
            generate(today);
        journeys[0].start = Day::new(2027, 4, 1);
        let (countries, cities, attractions, collections) = (None, None, None, None);
        let save = SavedAtlas {
            traveller, saved, lists, journeys, documents, alerts, recent_searches, countries, cities, attractions, collections,
        };
        let opened = save.open(today);
        assert_eq!(opened.journeys[0].end(), Day::new(2027, 4, 4));
        assert_eq!(opened.journeys[1..], generate(today).journeys[1..], "a sound one is as it was");
    }
}
