//! Prices without floats, and the periods of subscriptions.

use serde::{Deserialize, Serialize};

/// What a store asks for something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Price {
    /// The only text to show. The store wrote it, for the country and language of the account.
    pub display: String,
    /// The same as a decimal, such as `1299.99`. For sorting and comparing, never for showing.
    pub amount: String,
    /// ISO 4217, such as `USD`.
    pub currency: String,
}

impl Price {
    /// A price from its decimal string, or `None` when `amount` is not one.
    #[must_use]
    pub fn new(display: impl Into<String>, amount: impl Into<String>, currency: impl Into<String>) -> Option<Self> {
        let amount = amount.into();
        parts(&amount)?;
        Some(Self { display: display.into(), amount, currency: currency.into() })
    }

    /// A price from millionths of the currency, as Google Play has it.
    #[must_use]
    pub fn from_micros(display: impl Into<String>, micros: u64, currency: impl Into<String>) -> Self {
        Self { display: display.into(), amount: decimal(micros, 6), currency: currency.into() }
    }

    /// The amount in millionths, to compare two prices of one currency. `None` when it does not fit.
    #[must_use]
    pub fn micros(&self) -> Option<u64> {
        let (whole, part) = parts(&self.amount)?;
        let part = format!("{part:0<6}");
        whole.parse::<u64>().ok()?.checked_mul(1_000_000)?.checked_add(part.get(..6)?.parse().ok()?)
    }
}

/// The digits before and after the point.
fn parts(amount: &str) -> Option<(&str, &str)> {
    let (whole, part) = amount.split_once('.').unwrap_or((amount, "0"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) && digits(part)).then_some((whole, part))
}

/// `value` with `places` digits after the point, without the zeros nobody reads, and with two of them at least.
fn decimal(value: u64, places: u32) -> String {
    let unit = 10_u64.pow(places);
    let part = format!("{:0width$}", value % unit, width = places as usize);
    let kept = part.trim_end_matches('0').len().max(2);
    format!("{}.{}", value / unit, &part[..kept])
}

/// The unit of a [`Period`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Days.
    Day,
    /// Weeks.
    Week,
    /// Months.
    Month,
    /// Years.
    Year,
}

/// How long something lasts, such as a month.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    /// How many.
    pub count: u32,
    /// Of what.
    pub unit: Unit,
}

const DAY_MS: u64 = 86_400_000;

impl Period {
    /// `count` times `unit`.
    #[must_use]
    pub const fn new(count: u32, unit: Unit) -> Self {
        Self { count, unit }
    }

    /// Reads ISO 8601 with one unit, `P1M`, as both stores write it. `P7D` stays seven days.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let body = text.strip_prefix('P')?;
        let unit = match body.chars().last()? {
            'D' => Unit::Day,
            'W' => Unit::Week,
            'M' => Unit::Month,
            'Y' => Unit::Year,
            _ => return None,
        };
        let count: u32 = body[..body.len() - 1].parse().ok().filter(|count| *count > 0)?;
        Some(Self { count, unit })
    }

    /// About how long it is, with 30 days to a month and 365 to a year. For a deadline and a test, never to
    /// compute when a real subscription ends: the store says that.
    #[must_use]
    pub const fn about_ms(self) -> u64 {
        let days = match self.unit {
            Unit::Day => 1,
            Unit::Week => 7,
            Unit::Month => 30,
            Unit::Year => 365,
        };
        self.count as u64 * days * DAY_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_decimal_strings_and_survive_the_trip() {
        for (micros, amount) in [(990_000, "0.99"), (1_299_990_000, "1299.99"), (12_000_000, "12.00"), (1_234_567, "1.234567"), (0, "0.00")] {
            let price = Price::from_micros("x", micros, "USD");
            assert_eq!(price.amount, amount);
            assert_eq!(price.micros(), Some(micros));
        }
        assert_eq!(Price::new("¥1,200", "1200", "JPY").and_then(|price| price.micros()), Some(1_200_000_000));
        for wrong in ["", "1,99", "1.", ".5", "-1", "1e3", "NaN"] {
            assert_eq!(Price::new("x", wrong, "USD"), None, "{wrong}");
        }
    }

    #[test]
    fn periods_are_read_as_the_stores_write_them() {
        assert_eq!(Period::parse("P1M"), Some(Period::new(1, Unit::Month)));
        assert_eq!(Period::parse("P3D").map(Period::about_ms), Some(3 * DAY_MS));
        for wrong in ["", "P", "1M", "P0D", "PT1H", "P1M2D"] {
            assert_eq!(Period::parse(wrong), None, "{wrong}");
        }
    }
}
