//! What a person types, and the cents it means.

use crate::data::Cents;

/// The largest amount one entry may hold: ten billion units. Hundreds of thousands of them still add
/// up without overflowing, and nothing real is refused.
const LARGEST: f64 = 10_000_000_000.0;

/// The cents `typed` means, or `None` when it is not an amount this app can keep. `inf` and `1e30`
/// are numbers to a parser and neither is money.
#[must_use]
pub fn parse(typed: &str) -> Option<Cents> {
    let units: f64 = typed.trim().parse().ok()?;
    (units.is_finite() && units.abs() <= LARGEST).then(|| (units * 100.0).round() as Cents)
}

/// Whether `typed` is an amount, for a form that has to say so before it is saved.
#[must_use]
pub fn is_amount(typed: &str) -> bool {
    parse(typed).is_some()
}

/// `amount` as a person would type it, with no sign of the currency: `-829.40`.
#[must_use]
pub fn plain(amount: Cents) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", amount.unsigned_abs() / 100, amount.unsigned_abs() % 100)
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
        for wrong in ["", "six", "1,000", "inf", "-inf", "NaN", "1e30"] {
            assert_eq!(parse(wrong), None, "`{wrong}` is not money");
        }
    }

    #[test]
    fn what_a_form_is_opened_with_is_what_it_reads_back() {
        for amount in [0, 5, 99, 650, -82_940, -5, 123_456_789] {
            assert_eq!(parse(&plain(amount)), Some(amount), "{}", plain(amount));
        }
        assert_eq!(plain(-5), "-0.05");
    }

    #[test]
    fn a_sign_comes_from_the_direction_and_not_from_the_digits() {
        assert_eq!(signed(650, false), -650);
        assert_eq!(signed(-650, false), -650);
        assert_eq!(signed(-650, true), 650);
    }
}
