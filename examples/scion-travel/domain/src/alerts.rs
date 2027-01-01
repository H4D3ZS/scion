//! What is worth telling the traveller today.
//!
//! Every alert is a sentence that is true of the atlas, worked out again after each change and on each new day by [`refresh`]. Nothing
//! is told that the application cannot know: there are no prices and no rooms in it. What is kept is whether one was read, and
//! that it was wiped away.

use crate::data::{Alert, Atlas, Day, Document};
use crate::traveller::Validity;
use crate::trip::{self, When};

/// How many days before it begins a journey is worth a line.
const AHEAD: u32 = 30;
/// The group of the alerts about the disk, which are not worked out here.
pub const STORAGE: &str = "Storage";

/// Brings the alerts of `atlas` up to `today`.
pub fn refresh(atlas: &mut Atlas, today: Day) {
    let facts = facts(atlas, today);
    // Wiped away for as long as it is true. If it is true again after that, it is new.
    atlas.dismissed.retain(|id| facts.iter().any(|fact| fact.id == *id));
    let before = std::mem::take(&mut atlas.alerts);
    let was_read = |id| before.iter().any(|alert| alert.id == id && alert.group != STORAGE && alert.read);
    let current = facts.into_iter().filter(|fact| !atlas.dismissed.contains(&fact.id)).map(|fact| Alert { read: was_read(fact.id), ..fact });
    atlas.alerts = before.iter().filter(|alert| alert.group == STORAGE).cloned().chain(current).collect();
}

/// Wipes an alert away.
pub fn dismiss(atlas: &mut Atlas, id: u32) {
    if atlas.alerts.iter().any(|alert| alert.id == id && alert.group != STORAGE) {
        atlas.dismissed.push(id);
    }
    atlas.alerts.retain(|alert| alert.id != id);
}

/// `in 3 days`, for a sentence.
fn in_days(days: u32) -> String {
    match days {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        days => format!("in {days} days"),
    }
}

fn facts(atlas: &Atlas, today: Day) -> Vec<Alert> {
    // The same id for the same thing at the same time: its kind, which one, and what it depends on.
    let id = |kind: u32, which: u32, when: i64| (kind << 28) | ((which & 0xFFF) << 16) | (when as u32 & 0xFFFF);
    let alert = |id, group: &str, title, detail| Alert { id, group: group.into(), title, detail, read: false };
    let mut out = Vec::new();
    let mut journeys = atlas.journeys.clone();
    trip::in_order(&mut journeys, today);
    for journey in &journeys {
        let (name, when) = (&journey.name, trip::when(journey, today));
        if matches!(when, When::Over(_)) {
            continue;
        }
        let (packed, total) = journey.packed();
        let left = match total - packed {
            0 => "Everything on the list is packed.".to_string(),
            1 => "One thing on the list is still to be packed.".to_string(),
            left => format!("{left} things on the list are still to be packed."),
        };
        match when {
            When::Ahead(days) if days <= AHEAD => {
                out.push(alert(id(1, journey.id, journey.start.epoch_day()), "Journeys", format!("{name} begins {}", in_days(days)), left));
            }
            When::Running(day, of) => {
                let stops = journey.days.get(day as usize - 1).map_or(0, |day| day.stops.len());
                let plan = match stops {
                    0 => "Nothing is planned for today.".to_string(),
                    1 => "There is one stop today.".to_string(),
                    stops => format!("There are {stops} stops today."),
                };
                out.push(alert(id(2, journey.id, today.epoch_day()), "Journeys", format!("{name}: day {day} of {of}"), plan));
            }
            _ => {}
        }
        let sum = trip::reckon(journey);
        if sum.left().is_none() {
            out.push(alert(id(3, journey.id, 0), "Journeys", format!("{name} is over its budget"), "The page of the budget says where it went.".into()));
        }
    }
    // A paper that is no use any more before one is back from the next journey. Not a visa: where one is good is not written down here.
    if let Some(journey) = journeys.iter().find(|journey| !matches!(trip::when(journey, today), When::Over(_))) {
        let counts = |paper: &&Document| ["Identity", "Cover"].contains(&paper.kind.as_str()) && paper.expires >= today && paper.expires < journey.end();
        for paper in atlas.documents.iter().filter(counts) {
            let days = match paper.expires.days_until(journey.end()) {
                1 => "a day".to_string(),
                days => format!("{days} days"),
            };
            let detail = format!("{} ends {days} after it.", journey.name);
            out.push(alert(id(4, paper.id, i64::from(journey.id)), "Documents", format!("{} runs out before you are back", paper.title), detail));
        }
    }
    for paper in &atlas.documents {
        let left = today.days_until(paper.expires);
        let when = paper.expires.epoch_day();
        let line = if paper.is_booking() {
            (0..=7).contains(&left).then(|| (format!("{} leaves {}", paper.title, in_days(left as u32)), format!("The reference is {}.", paper.reference)))
        } else {
            match Validity::with_days_left(left) {
                Validity::Expired => Some((format!("{} has expired", paper.title), "Take it off your documents, or write down the new one.".to_string())),
                Validity::RenewSoon => Some((format!("{} runs out {}", paper.title, in_days(left as u32)), "Renewing one takes longer than one thinks.".to_string())),
                Validity::Good => None,
            }
        };
        if let Some((title, detail)) = line {
            out.push(alert(id(5, paper.id, when), "Documents", title, detail));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::generate;

    const TODAY: Day = Day::new(2026, 12, 12);

    fn titles(atlas: &Atlas) -> Vec<&str> {
        atlas.alerts.iter().map(|alert| alert.title.as_str()).collect()
    }

    #[test]
    fn what_is_told_is_true_on_its_day() {
        let mut atlas = generate(TODAY);
        assert_eq!(titles(&atlas), ["Coastal Portugal begins in 23 days", "Travel insurance runs out in 41 days"]);
        refresh(&mut atlas, TODAY.plus_days(24));
        assert_eq!(titles(&atlas), ["Coastal Portugal: day 2 of 4", "Travel insurance runs out in 17 days"]);
        refresh(&mut atlas, TODAY.plus_days(16));
        assert!(titles(&atlas).contains(&"Flight to Lisbon leaves in 7 days"), "{:?}", titles(&atlas));
        refresh(&mut atlas, TODAY.plus_days(50));
        assert!(titles(&atlas).contains(&"Travel insurance has expired"), "{:?}", titles(&atlas));
    }

    #[test]
    fn a_paper_that_runs_out_on_the_way_is_worth_saying() {
        let mut atlas = generate(TODAY);
        atlas.documents[0].expires = atlas.journeys[0].start.plus_days(1);
        refresh(&mut atlas, TODAY);
        assert!(titles(&atlas).contains(&"Passport runs out before you are back"), "{:?}", titles(&atlas));
        atlas.documents[0].expires = atlas.journeys[1].start;
        refresh(&mut atlas, TODAY);
        assert!(titles(&atlas).iter().all(|title| !title.contains("before you are back")), "the journey after the next one is far away");
    }

    #[test]
    fn one_that_was_read_or_wiped_away_stays_so_while_it_is_true() {
        let mut atlas = generate(TODAY);
        atlas.alerts[0].read = true;
        let wiped = atlas.alerts[1].id;
        dismiss(&mut atlas, wiped);
        refresh(&mut atlas, TODAY.plus_days(1));
        assert_eq!((titles(&atlas), atlas.alerts[0].read), (vec!["Coastal Portugal begins in 22 days"], true));
        let once = atlas.clone();
        refresh(&mut atlas, TODAY.plus_days(1));
        assert_eq!(atlas, once);
        // A new paper is new.
        atlas.documents[2].expires = TODAY.plus_days(30);
        refresh(&mut atlas, TODAY.plus_days(1));
        assert_eq!(titles(&atlas).len(), 2);
    }
}
