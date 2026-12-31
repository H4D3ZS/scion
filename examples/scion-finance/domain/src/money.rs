//! What a person types, and the cents it means.

use crate::data::Cents;

/// The largest amount one entry may hold: ten billion units. Hundreds of thousands of them still add
/// up without overflowing, and nothing real is refused.
const LARGEST: Cents = 1_000_000_000_000;

/// The cents `typed` means, or `None` when it is not an amount this app can keep.
///
/// The decimal sign is a point or a comma, whichever is typed, before one or two digits. Where both are there, the last one is it
/// and the others stand between thousands. What could mean two things is refused, and not guessed: `1.800` is a thousand to one
/// person and not quite two to another. A form asks the phone first how its owner writes a number.
#[must_use]
pub fn parse(typed: &str) -> Option<Cents> {
    let typed = typed.trim();
    let (is_negative, digits) = typed.strip_prefix(['-', '\u{2212}']).map_or((false, typed), |rest| (true, rest));
    let split = digits.rfind(['.', ',']);
    let (units, cents) = split.map_or((digits, ""), |at| (&digits[..at], &digits[at + 1..]));
    let decimal = split.map(|at| digits.as_bytes()[at] as char);
    let thousands = if decimal == Some(',') { '.' } else { ',' };
    let is_all_digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    let grouped: Vec<&str> = units.split(thousands).collect();
    let is_grouped = grouped.len() == 1 || (grouped[0].len() <= 3 && !grouped[0].is_empty() && grouped[1..].iter().all(|group| group.len() == 3));
    if cents.len() > 2 || !is_all_digits(cents) || !is_grouped || !grouped.iter().all(|group| is_all_digits(group)) {
        return None;
    }
    let units = grouped.concat();
    if units.is_empty() && cents.is_empty() {
        return None;
    }
    let units: Cents = if units.is_empty() { 0 } else { units.parse().ok()? };
    let cents: Cents = format!("{cents:0<2}").parse().ok()?;
    let amount = units.checked_mul(100)?.checked_add(cents)?;
    kept(if is_negative { -amount } else { amount })
}

/// `amount`, if it is one that this app can keep.
#[must_use]
pub fn kept(amount: Cents) -> Option<Cents> {
    (-LARGEST..=LARGEST).contains(&amount).then_some(amount)
}

/// Whether `currency`, by its ISO code, is divided into hundredths. The ledger counts hundredths of every currency all the same,
/// and only what is written changes.
#[must_use]
pub fn has_cents(currency: &str) -> bool {
    !matches!(currency, "JPY" | "KRW" | "VND" | "CLP" | "ISK")
}

/// `amount` as money going out, or coming in.
#[must_use]
pub const fn signed(amount: Cents, coming_in: bool) -> Cents {
    if coming_in { amount.abs() } else { -amount.abs() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_read_to_the_cent() {
        assert_eq!(parse("6.50"), Some(650));
        assert_eq!(parse(" 12 "), Some(1_200));
        assert_eq!(parse("-829.4"), Some(-82_940));
        assert_eq!(parse("0.29"), Some(29), "0.29 * 100 is 28.999.. in binary");
        assert_eq!(parse("1234567.89"), Some(123_456_789));
        for (typed, cents) in [("12,50", 1_250), ("12,5", 1_250), (",5", 50), ("7.", 700), ("1,234.56", 123_456), ("1.234,56", 123_456), ("\u{2212}3", -300)] {
            assert_eq!(parse(typed), Some(cents), "`{typed}`");
        }
        for wrong in ["", "-", ".", "six", "1,000", "1.800", "12.345", "1,23.45", ",234.50", "1 200", "1e3", "inf", "-inf", "NaN", "1e30", "99999999999999999999"] {
            assert_eq!(parse(wrong), None, "`{wrong}` is not money");
        }
    }

    #[test]
    fn a_sign_comes_from_the_direction_and_not_from_the_digits() {
        assert_eq!(signed(650, false), -650);
        assert_eq!(signed(-650, false), -650);
        assert_eq!(signed(-650, true), 650);
    }
}
