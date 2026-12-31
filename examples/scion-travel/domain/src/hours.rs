//! When a place is open, and whether a stop fits into that.

use crate::data::Day;

/// Minutes in a day.
pub const A_DAY: u32 = 24 * 60;

/// The hours a place keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hours {
    /// When it opens, in minutes from midnight.
    pub opens: u32,
    /// When it closes.
    pub closes: u32,
    /// The day of the week it stays shut, 0 being Monday.
    pub shut_on: Option<u32>,
}

/// Why a stop does not fit into the hours of its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shut {
    /// It stays shut on that day of the week.
    AllDay,
    /// It opens later: at this minute.
    Until(u32),
    /// It has closed: at this minute.
    Since(u32),
    /// It closes while one is still there: at this minute.
    Before(u32),
}

impl Hours {
    /// The hours that a guide's line says: `09:00 – 18:00, daily`, `07:00 – 14:00, closed Sundays`. `None` for a place that is
    /// always open, and for a line that says something else.
    #[must_use]
    pub fn read(line: &str) -> Option<Self> {
        let (times, days) = line.split_once(',').unwrap_or((line, ""));
        let (opens, closes) = times.split_once('\u{2013}')?;
        let minute = |time: &str| -> Option<u32> {
            let (hour, minute) = time.trim().split_once(':')?;
            let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
            (hour <= 24 && minute < 60).then_some(hour * 60 + minute)
        };
        const DAYS: [&str; 7] = ["Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays", "Sundays"];
        let shut_on = days.trim().strip_prefix("closed ").and_then(|name| DAYS.iter().position(|day| *day == name));
        Some(Self { opens: minute(opens)?, closes: minute(closes)?, shut_on: shut_on.map(|day| day as u32) })
    }

    /// What is wrong with being there on `date` from minute `at` on, for `length` minutes. `None` when it fits.
    #[must_use]
    pub fn shut(self, date: Day, at: u32, length: u32) -> Option<Shut> {
        if self.shut_on == Some(date.weekday()) {
            Some(Shut::AllDay)
        } else if at < self.opens {
            Some(Shut::Until(self.opens))
        } else if at >= self.closes {
            Some(Shut::Since(self.closes))
        } else {
            (at + length > self.closes).then_some(Shut::Before(self.closes))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUNDAY: Day = Day::new(2026, 12, 13);

    #[test]
    fn a_line_of_a_guide_is_read() {
        assert_eq!(Hours::read("09:00 \u{2013} 18:00, daily"), Some(Hours { opens: 540, closes: 1_080, shut_on: None }));
        assert_eq!(Hours::read("07:00 \u{2013} 14:00, closed Sundays"), Some(Hours { opens: 420, closes: 840, shut_on: Some(6) }));
        assert_eq!(Hours::read("Always open"), None);
        assert_eq!(Hours::read("25:00 \u{2013} 14:00"), None);
    }

    #[test]
    fn every_sight_is_always_open_or_has_hours_that_can_be_read() {
        for sight in crate::data::generate(SUNDAY).attractions {
            let hours = Hours::read(&sight.hours);
            assert_eq!(hours.is_none(), sight.hours == "Always open", "{}: {}", sight.name, sight.hours);
            assert!(hours.is_none_or(|h| h.opens + sight.minutes <= h.closes), "{} takes longer than it is open", sight.name);
        }
    }

    #[test]
    fn a_stop_fits_or_it_is_said_why_not() {
        let market = Hours { opens: 420, closes: 840, shut_on: Some(6) };
        let monday = SUNDAY.plus_days(1);
        assert_eq!(market.shut(SUNDAY, 600, 60), Some(Shut::AllDay));
        assert_eq!(market.shut(monday, 180, 60), Some(Shut::Until(420)));
        assert_eq!(market.shut(monday, 840, 60), Some(Shut::Since(840)));
        assert_eq!(market.shut(monday, 800, 60), Some(Shut::Before(840)));
        assert_eq!(market.shut(monday, 780, 60), None, "until the last minute");
    }
}
