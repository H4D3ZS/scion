//! Turning the atlas's numbers into the strings a travel screen shows.

use crate::data::{Day, Units};
use crate::domain::hours::{Hours, Shut};
use crate::domain::trip::When;
use scion::scion_core::region::{DateOrder, region};

/// Month names, January first.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A month's full name, `1` being January. Anything out of range reads as an empty month rather
/// than panicking on a date that came back wrong from a save.
#[must_use]
pub fn month_name(month: u32) -> &'static str {
    MONTHS.get(month.saturating_sub(1) as usize).copied().unwrap_or("")
}

/// A month's three-letter name.
#[must_use]
pub fn month_short(month: u32) -> &'static str {
    let name = month_name(month);
    name.get(..3).unwrap_or(name)
}

/// `Mon`, for the weekday strip of a journey.
#[must_use]
pub fn weekday_short(date: Day) -> &'static str {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][date.weekday() as usize % 7]
}

/// `12 Dec`, or `Dec 12`: the form a list row uses.
#[must_use]
pub fn short_date(date: Day) -> String {
    region().day_and_month(date.day, month_short(date.month))
}

/// `12 December 2026`, or `December 12, 2026`, for a detail screen.
#[must_use]
pub fn long_date(date: Day) -> String {
    region().day_month_year(date.day, month_name(date.month), date.year)
}

/// `12 – 16 Dec` for a journey that stays in one month, `28 Dec – 3 Jan` when it does not, and `30 – 31 Dec 2027` for one that
/// does not end in the year of `today`.
#[must_use]
pub fn date_range(from: Day, to: Day, today: Day) -> String {
    let range = days_and_months(from, to);
    if to.year == today.year { range } else { format!("{range} {}", to.year) }
}

fn days_and_months(from: Day, to: Day) -> String {
    if from == to {
        return short_date(from);
    }
    if from.year == to.year && from.month == to.month {
        let month = month_short(to.month);
        return match region().date_order {
            DateOrder::DayMonthYear => format!("{} \u{2013} {} {month}", from.day, to.day),
            _ => format!("{month} {} \u{2013} {}", from.day, to.day),
        };
    }
    format!("{} \u{2013} {}", short_date(from), short_date(to))
}

/// `In 23 days`, `Tomorrow`, `Today`, `Started`, `Last month` — a countdown a person reads.
#[must_use]
pub fn countdown(days: i32) -> String {
    match days {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        2..=45 => format!("In {days} days"),
        46..=i32::MAX => format!("In {} weeks", days / 7),
        -1 => "Yesterday".to_string(),
        _ => format!("{} days ago", -days),
    }
}

/// Where a journey is in time: `In 23 days`, `Day 2 of 4`, `Ended 9 days ago`.
#[must_use]
pub fn when(when: When) -> String {
    match when {
        When::Ahead(days) => countdown(days as i32),
        When::Running(1, 1) => "Today".to_string(),
        When::Running(day, of) => format!("Day {day} of {of}"),
        When::Over(1) => "Ended yesterday".to_string(),
        When::Over(days @ 2..=45) => format!("Ended {days} days ago"),
        When::Over(days @ 46..=364) => format!("Ended {} weeks ago", days / 7),
        When::Over(_) => "Over a year ago".to_string(),
    }
}

/// Why a stop does not fit into the hours of its place, as a line beside it.
#[must_use]
pub fn shut(shut: Shut) -> String {
    match shut {
        Shut::AllDay => "Closed on this day".to_string(),
        Shut::Until(minute) => format!("Opens at {}", clock(minute)),
        Shut::Since(minute) => format!("Closed since {}", clock(minute)),
        Shut::Before(minute) => format!("Closes at {}", clock(minute)),
    }
}

/// `09:30`, or `9:30 AM`, from minutes since midnight.
#[must_use]
pub fn clock(minute: u32) -> String {
    region().write_time(minute)
}

/// The hours of a place as a guide has them, `09:00 – 18:00, daily`, with the times as one writes them here.
#[must_use]
pub fn hours(line: &str) -> String {
    let Some(hours) = Hours::read(line) else { return line.to_string() };
    let days = line.split_once(',').map_or("", |(_, days)| days);
    let days = if days.is_empty() { String::new() } else { format!(",{days}") };
    format!("{} \u{2013} {}{days}", clock(hours.opens), clock(hours.closes))
}

/// `1h 30m`, `45m`, `2h` — how long to allow for something.
#[must_use]
pub fn duration(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// `$1,240`, grouped in threes. Travel figures are whole units: nobody budgets a trip in cents.
#[must_use]
pub fn money(amount: u32, currency: &str) -> String {
    format!("{}{}", symbol(currency), region().write_amount(i64::from(amount), 0))
}

/// What a currency is written with, from the code the atlas stores.
#[must_use]
pub fn symbol(currency: &str) -> &str {
    match currency {
        "USD" | "AUD" | "CAD" | "NZD" => "$",
        "EUR" => "\u{20ac}",
        "GBP" => "\u{a3}",
        "JPY" => "\u{a5}",
        other => other,
    }
}

/// `$1.2k` for an axis tick or a tight card.
#[must_use]
pub fn compact_money(amount: u32, currency: &str) -> String {
    let unit = symbol(currency);
    match amount {
        0..=999 => format!("{unit}{amount}"),
        1_000..=9_999 => format!("{unit}{}k", region().plain_amount(i64::from(amount / 100), 1)),
        _ => format!("{unit}{}k", amount / 1_000),
    }
}

/// `24°C` or `75°F`, whichever the traveller reads.
#[must_use]
pub fn temperature(celsius: i32, units: Units) -> String {
    match units {
        Units::Metric => format!("{celsius}\u{b0}C"),
        Units::Imperial => format!("{}\u{b0}F", (celsius * 9) / 5 + 32),
    }
}

/// `4 km` or `2 mi`, and `1.2 km` where that is a difference to somebody on foot.
#[must_use]
pub fn distance(km: f32, units: Units) -> String {
    match units {
        Units::Metric => format!("{} km", few(km)),
        Units::Imperial => format!("{} mi", few(km * 0.621_371)),
    }
}

/// A figure with one decimal below ten, unless that is nought.
fn few(amount: f32) -> String {
    let tenths = (amount * 10.0).round() as i64;
    if tenths >= 100 || tenths % 10 == 0 { (amount.round() as i64).to_string() } else { region().plain_amount(tenths, 1) }
}

/// `4 days`, with the singular when it is one.
#[must_use]
pub fn days(n: u32) -> String {
    if n == 1 { "1 day".to_string() } else { format!("{n} days") }
}

/// `62%`, rounded, never past 100 so a label matches its bar.
#[must_use]
pub fn percent(fraction: f32) -> String {
    format!("{}%", (fraction.clamp(0.0, 1.0) * 100.0).round() as i32)
}

/// `Free` where something costs nothing, the price otherwise.
#[must_use]
pub fn entry_price(price: u32, currency: &str) -> String {
    if price == 0 { "Free".to_string() } else { money(price, currency) }
}

/// The initials in a traveller's circle: `Alex Rivera` is `AR`.
#[must_use]
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    match words.as_slice() {
        [] => "?".to_string(),
        [one] => one.chars().filter(|c| c.is_alphanumeric()).take(2).collect::<String>().to_uppercase(),
        [first, rest @ ..] => {
            let last = rest.last().copied().unwrap_or(first);
            [first, last].iter().filter_map(|w| w.chars().next()).collect::<String>().to_uppercase()
        }
    }
}

/// A list written the way a sentence writes it: `Food, History and Nature`.
#[must_use]
pub fn and_list(parts: &[&str]) -> String {
    match parts {
        [] => String::new(),
        [one] => (*one).to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_the_way_a_person_says_them() {
        let d = Day::new(2026, 12, 12);
        assert_eq!(short_date(d), "12 Dec");
        assert_eq!(long_date(d), "12 December 2026");
        assert_eq!(month_short(1), "Jan");
        assert_eq!(month_name(13), "", "a month out of range is empty, not a panic");
        assert_eq!(weekday_short(Day::new(2026, 12, 14)), "Mon");
        assert_eq!(date_range(d, Day::new(2026, 12, 16), d), "12 \u{2013} 16 Dec");
        assert_eq!(date_range(Day::new(2026, 12, 28), Day::new(2027, 1, 3), d), "28 Dec \u{2013} 3 Jan 2027");
        assert_eq!(date_range(d, d, d), "12 Dec");
        assert_eq!(date_range(Day::new(2027, 12, 30), Day::new(2027, 12, 31), d), "30 \u{2013} 31 Dec 2027");
    }

    #[test]
    fn a_countdown_is_relative_until_it_stops_helping() {
        assert_eq!(countdown(0), "Today");
        assert_eq!(countdown(1), "Tomorrow");
        assert_eq!(countdown(23), "In 23 days");
        assert_eq!(countdown(118), "In 16 weeks");
        assert_eq!(countdown(-1), "Yesterday");
        assert_eq!(countdown(-9), "9 days ago");
        assert_eq!(when(When::Ahead(1)), "Tomorrow");
        assert_eq!(when(When::Running(2, 4)), "Day 2 of 4");
        assert_eq!((when(When::Over(1)), when(When::Over(60))), ("Ended yesterday".into(), "Ended 8 weeks ago".into()));
    }

    #[test]
    fn times_and_durations() {
        assert_eq!(clock(9 * 60 + 30), "09:30");
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(24 * 60), "00:00", "midnight comes round");
        use scion::scion_core::region::{Region, set_region};
        set_region(Region { is_24_hour: false, date_order: DateOrder::MonthDayYear, ..Region::default() });
        assert_eq!(hours("09:00 \u{2013} 18:00, daily"), "9:00 AM \u{2013} 6:00 PM, daily");
        assert_eq!(hours("Always open"), "Always open");
        let day = Day::new(2026, 12, 12);
        assert_eq!(date_range(day, Day::new(2026, 12, 16), day), "Dec 12 \u{2013} 16");
        set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() });
        assert_eq!((money(1_240, "EUR").as_str(), compact_money(1_240, "EUR").as_str()), ("\u{20ac}1.240", "\u{20ac}1,2k"));
        set_region(Region::default());
        assert_eq!(duration(45), "45m");
        assert_eq!(duration(120), "2h");
        assert_eq!(duration(90), "1h 30m");
    }

    #[test]
    fn figures_are_whole_units_and_grouped() {
        assert_eq!(money(1_240, "USD"), "$1,240");
        assert_eq!(money(0, "EUR"), "\u{20ac}0");
        assert_eq!(money(1_000_000, "GBP"), "\u{a3}1,000,000");
        assert_eq!(money(95, "MAD"), "MAD95", "an unknown code is printed as it stands");
        assert_eq!(compact_money(1_240, "USD"), "$1.2k");
        assert_eq!(compact_money(24_000, "USD"), "$24k");
        assert_eq!(compact_money(420, "USD"), "$420");
        assert_eq!(entry_price(0, "USD"), "Free");
        assert_eq!(entry_price(18, "USD"), "$18");
    }

    #[test]
    fn units_follow_the_traveller() {
        assert_eq!(temperature(24, Units::Metric), "24\u{b0}C");
        assert_eq!(temperature(24, Units::Imperial), "75\u{b0}F");
        assert_eq!((distance(4.0, Units::Metric).as_str(), distance(1.24, Units::Metric).as_str(), distance(23.6, Units::Metric).as_str()), ("4 km", "1.2 km", "24 km"));
        assert_eq!(distance(4.0, Units::Imperial), "2.5 mi");
        assert_eq!(days(1), "1 day");
        assert_eq!(days(4), "4 days");
        assert_eq!(percent(1.4), "100%");
    }

    #[test]
    fn names_and_lists() {
        assert_eq!(initials("Alex Rivera"), "AR");
        assert_eq!(initials("Lisbon"), "LI");
        assert_eq!(initials(" "), "?");
        assert_eq!(and_list(&[]), "");
        assert_eq!(and_list(&["Food"]), "Food");
        assert_eq!(and_list(&["Food", "History"]), "Food and History");
        assert_eq!(and_list(&["Food", "History", "Nature"]), "Food, History and Nature");
    }
}
