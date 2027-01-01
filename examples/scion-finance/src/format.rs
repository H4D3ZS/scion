//! Turning numbers into the strings a finance screen shows.

use crate::data::{Cents, Day};
use crate::domain::{money, report};
use scion::scion_core::region::region;

/// What a currency is written with, from what it is stored as.
///
/// A ledger keeps the ISO code, because that is what a rate, a statement or an export means by
/// "the currency"; a screen wants the sign. Anything unrecognised is printed as it stands, so a
/// symbol passed straight in still works.
#[must_use]
pub fn symbol(currency: &str) -> &str {
    match currency {
        "USD" | "AUD" | "CAD" | "NZD" => "$",
        "EUR" => "\u{20ac}",
        "GBP" => "\u{a3}",
        "JPY" | "CNY" => "\u{a5}",
        "INR" => "\u{20b9}",
        other => other,
    }
}

/// `$1,204.50`, or `-$84.00` when `amount` is negative, with the signs of the place the phone is in.
#[must_use]
pub fn money(amount: Cents, currency: &str) -> String {
    written(amount, currency, money::has_cents(currency))
}

/// `$2,089` and `$2,088.90`: the same amount as [`money`], without cents that are nothing.
#[must_use]
pub fn plain_money(amount: Cents, currency: &str) -> String {
    written(amount, currency, money::has_cents(currency) && amount % 100 != 0)
}

/// `$47,636`: [`money`] to the nearest whole unit, where cents are more than is asked.
#[must_use]
pub fn whole_money(amount: Cents, currency: &str) -> String {
    written(amount, currency, false)
}

fn written(amount: Cents, currency: &str, has_cents: bool) -> String {
    let (sign, amount) = (if amount < 0 { "-" } else { "" }, amount.saturating_abs());
    // A currency without a smaller unit has no place for one.
    let figure = if has_cents { region().write_amount(amount, 2) } else { region().write_amount((amount + 50) / 100, 0) };
    format!("{sign}{}{figure}", symbol(currency))
}

/// `amount` as it stands in a field that somebody goes on typing in: `829.40`, or `829,40`.
#[must_use]
pub fn edit_money(amount: Cents, currency: &str) -> String {
    if money::has_cents(currency) { region().plain_amount(amount, 2) } else { region().plain_amount(amount / 100, 0) }
}

/// The cents that were typed, read the way one writes an amount here, and in the other way where that can mean only one thing:
/// `12,50` is twelve and a half everywhere.
#[must_use]
pub fn read_money(typed: &str) -> Option<Cents> {
    region().read_amount(typed, 2).map_or_else(|| money::parse(typed), money::kept)
}

/// Whether `typed` is an amount, for a rule of a form.
#[must_use]
pub fn is_money(typed: &str) -> bool {
    read_money(typed).is_some()
}

/// `+$1,204.50` or `-$84.00`: the same as [`money`] but a credit says so.
#[must_use]
pub fn signed_money(amount: Cents, currency: &str) -> String {
    if amount > 0 { format!("+{}", money(amount, currency)) } else { money(amount, currency) }
}

/// `$1.2k`, `$14k`, `$1.3M` — for an axis tick or a tight card where the cents are noise.
#[must_use]
pub fn compact_money(amount: Cents, currency: &str) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let units = (amount.unsigned_abs() / 100) as i64;
    let figure = match units {
        0..=999 => units.to_string(),
        1_000..=9_999 => format!("{}k", region().plain_amount(units / 100, 1)),
        10_000..=999_999 => format!("{}k", units / 1_000),
        _ => format!("{}M", region().plain_amount(units / 100_000, 1)),
    };
    format!("{sign}{}{figure}", symbol(currency))
}

/// `12 Dec`, or `Dec 12`: the form a transaction row uses.
#[must_use]
pub fn short_date(date: Day) -> String {
    region().day_and_month(date.day, Day::month_short(date.month))
}

/// `12 December 2026`, or `December 12, 2026`, for a detail screen.
#[must_use]
pub fn long_date(date: Day) -> String {
    region().day_month_year(date.day, Day::month_name(date.month), date.year)
}

/// `December 2026`, a month heading.
#[must_use]
pub fn month_title(date: Day) -> String {
    format!("{} {}", Day::month_name(date.month), date.year)
}

/// `Today`, `Yesterday`, `In 3 days`, `5 days ago` — relative where it helps, absolute where it
/// does not.
#[must_use]
pub fn relative_day(date: Day, today: Day) -> String {
    match date.ordinal() - today.ordinal() {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        -1 => "Yesterday".to_string(),
        d @ 2..=13 => format!("In {d} days"),
        d @ -13..=-2 => format!("{} days ago", -d),
        _ => short_date(date),
    }
}

/// [`relative_day`] after other words: "next in 4 days". A date stays as it is, and with it the name of its month.
#[must_use]
pub fn day_in_a_sentence(date: Day, today: Day) -> String {
    let says = relative_day(date, today);
    if says == short_date(date) { says } else { says.to_lowercase() }
}

/// `62%`, rounded, never past 100 so a progress label matches its bar.
#[must_use]
pub fn percent(fraction: f32) -> String {
    format!("{}%", (fraction.clamp(0.0, 1.0) * 100.0).round() as i32)
}

/// `+12%` or `-4%`, for a change against last month. `None` when there is nothing to compare to.
#[must_use]
pub fn delta_percent(now: Cents, before: Cents) -> Option<String> {
    report::change(now, before).map(|change| format!("{}{change}%", if change > 0 { "+" } else { "" }))
}

/// The initials shown in a merchant circle: `Blue Fig` is `BF`, `Fibrelink` is `FI`.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_groups_thousands_and_keeps_the_cents() {
        assert_eq!(money(120_450, "$"), "$1,204.50");
        assert_eq!(money(-8_400, "$"), "-$84.00");
        assert_eq!(money(0, "$"), "$0.00");
        assert_eq!(money(5, "$"), "$0.05");
        assert_eq!(money(1_000_000_000, "$"), "$10,000,000.00");
        assert_eq!(money(99_999, "€"), "€999.99");
        // The ledger stores the code; the screen shows the sign.
        assert_eq!(money(120_450, "USD"), "$1,204.50");
        assert_eq!(money(99_999, "EUR"), "€999.99");
        assert_eq!(compact_money(1_450_000, "GBP"), "£14k");
        assert_eq!(signed_money(452_000, "$"), "+$4,520.00");
        assert_eq!(signed_money(-1_199, "$"), "-$11.99");
        assert_eq!((money(125_000, "JPY").as_str(), money(99, "JPY").as_str()), ("¥1,250", "¥1"), "yen have no cents");
        assert_eq!((plain_money(208_900, "USD").as_str(), plain_money(208_890, "USD").as_str()), ("$2,089", "$2,088.90"));
    }

    #[test]
    fn compact_money_stays_short_at_every_size() {
        assert_eq!(compact_money(45_600, "$"), "$456");
        assert_eq!(compact_money(124_500, "$"), "$1.2k");
        assert_eq!(compact_money(1_450_000, "$"), "$14k");
        assert_eq!(compact_money(314_080_000, "$"), "$3.1M");
        assert_eq!(compact_money(-124_500, "$"), "-$1.2k");
        assert_eq!((whole_money(4_763_615, "$").as_str(), whole_money(-151, "$").as_str()), ("$47,636", "-$2"));
    }

    #[test]
    fn everything_is_written_and_read_the_way_it_is_done_here() {
        use scion::scion_core::region::{DateOrder, Region, set_region};
        set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() });
        assert_eq!((money(-120_450, "EUR").as_str(), compact_money(124_500, "EUR").as_str()), ("-€1.204,50", "€1,2k"));
        assert_eq!(edit_money(120_450, "EUR"), "1204,50");
        assert_eq!((read_money("1.204,50"), read_money("1.800"), read_money("12.50")), (Some(120_450), Some(180_000), Some(1_250)));
        set_region(Region { date_order: DateOrder::MonthDayYear, ..Region::default() });
        let day = Day::new(2026, 12, 12);
        assert_eq!((short_date(day).as_str(), long_date(day).as_str()), ("Dec 12", "December 12, 2026"));
        let (near, far) = (day_in_a_sentence(Day::new(2026, 12, 15), day), day_in_a_sentence(Day::new(2027, 2, 1), day));
        assert_eq!((near.as_str(), far.as_str()), ("in 3 days", "Feb 1"), "a month keeps its capital");
        assert_eq!((read_money("1,800"), read_money("1.800"), read_money("99999999999999")), (Some(180_000), None, None));
        set_region(Region::default());
    }

    #[test]
    fn dates_read_the_way_a_person_says_them() {
        let today = Day::new(2026, 12, 12);
        assert_eq!(short_date(today), "12 Dec");
        assert_eq!(long_date(today), "12 December 2026");
        assert_eq!(month_title(today), "December 2026");
        assert_eq!(relative_day(today, today), "Today");
        assert_eq!(relative_day(Day::new(2026, 12, 15), today), "In 3 days");
        assert_eq!(relative_day(Day::new(2026, 12, 10), today), "2 days ago");
        assert_eq!(relative_day(Day::new(2026, 11, 1), today), "1 Nov", "far enough away to want the date");
    }

    #[test]
    fn deltas_percentages_and_initials() {
        assert_eq!(percent(0.6234), "62%");
        assert_eq!(percent(1.4), "100%", "a bar cannot be more than full");
        assert_eq!(delta_percent(112, 100).as_deref(), Some("+12%"));
        assert_eq!(delta_percent(96, 100).as_deref(), Some("-4%"));
        assert_eq!(delta_percent(50, 0), None, "nothing to compare to");
        assert_eq!(initials("Blue Fig"), "BF");
        assert_eq!(initials("Fibrelink"), "FI");
        assert_eq!(initials("Cloudstore 200GB"), "C2");
        assert_eq!(initials("  "), "?");
    }
}
