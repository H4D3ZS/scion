//! Turning numbers into the strings a finance screen shows.

use crate::data::{Cents, Day};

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

/// `$1,204.50`, or `-$84.00` when `amount` is negative. Grouped in threes so a glance at a column
/// of them reads.
#[must_use]
pub fn money(amount: Cents, currency: &str) -> String {
    let currency = symbol(currency);
    let negative = amount < 0;
    let units = amount.unsigned_abs() / 100;
    let cents = amount.unsigned_abs() % 100;
    let mut grouped = String::new();
    let digits = units.to_string();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{}{currency}{grouped}.{cents:02}", if negative { "-" } else { "" })
}

/// `+$1,204.50` or `-$84.00`: the same as [`money`] but a credit says so.
#[must_use]
pub fn signed_money(amount: Cents, currency: &str) -> String {
    if amount > 0 { format!("+{}", money(amount, currency)) } else { money(amount, currency) }
}

/// `$1.2k`, `$14k`, `$1.3M` — for an axis tick or a tight card where the cents are noise.
#[must_use]
pub fn compact_money(amount: Cents, currency: &str) -> String {
    let currency = symbol(currency);
    let sign = if amount < 0 { "-" } else { "" };
    let units = amount.unsigned_abs() / 100;
    match units {
        0..=999 => format!("{sign}{currency}{units}"),
        1_000..=9_999 => format!("{sign}{currency}{}.{}k", units / 1_000, (units % 1_000) / 100),
        10_000..=999_999 => format!("{sign}{currency}{}k", units / 1_000),
        _ => format!("{sign}{currency}{}.{}M", units / 1_000_000, (units % 1_000_000) / 100_000),
    }
}

/// `12 Dec`, the form a transaction row uses.
#[must_use]
pub fn short_date(date: Day) -> String {
    format!("{} {}", date.day, Day::month_short(date.month))
}

/// `12 December 2026`, for a detail screen.
#[must_use]
pub fn long_date(date: Day) -> String {
    format!("{} {} {}", date.day, Day::month_name(date.month), date.year)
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

/// `text` after other words: "next in 4 days". A date that begins with its day stays as it is.
#[must_use]
pub fn in_a_sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_lowercase().chain(letters).collect())
}

/// `62%`, rounded, never past 100 so a progress label matches its bar.
#[must_use]
pub fn percent(fraction: f32) -> String {
    format!("{}%", (fraction.clamp(0.0, 1.0) * 100.0).round() as i32)
}

/// `130%`: the same as [`percent`], for the one figure that has to be able to pass 100.
#[must_use]
pub fn percent_used(ratio: f32) -> String {
    format!("{}%", (ratio.max(0.0) * 100.0).round() as i32)
}

/// `+12%` or `-4%`, for a change against last month. `None` when there is nothing to compare to.
#[must_use]
pub fn delta_percent(now: Cents, before: Cents) -> Option<String> {
    if before == 0 {
        return None;
    }
    let change = ((now - before) as f64 / before.abs() as f64 * 100.0).round() as i64;
    Some(format!("{}{change}%", if change > 0 { "+" } else { "" }))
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
    }

    #[test]
    fn compact_money_stays_short_at_every_size() {
        assert_eq!(compact_money(45_600, "$"), "$456");
        assert_eq!(compact_money(124_500, "$"), "$1.2k");
        assert_eq!(compact_money(1_450_000, "$"), "$14k");
        assert_eq!(compact_money(314_080_000, "$"), "$3.1M");
        assert_eq!(compact_money(-124_500, "$"), "-$1.2k");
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
        assert_eq!(percent_used(1.304), "130%", "a budget can be more than used up");
        assert_eq!(delta_percent(112, 100).as_deref(), Some("+12%"));
        assert_eq!(delta_percent(96, 100).as_deref(), Some("-4%"));
        assert_eq!(delta_percent(50, 0), None, "nothing to compare to");
        assert_eq!(initials("Blue Fig"), "BF");
        assert_eq!(initials("Fibrelink"), "FI");
        assert_eq!(initials("Cloudstore 200GB"), "C2");
        assert_eq!(initials("  "), "?");
    }
}
