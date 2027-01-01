//! Amounts of money as text.

/// `minor` units of a currency with a hundred of them, after its `symbol`: `money(120_450, "$")` is `$1,204.50`. Elsewhere this is
/// `format_cents`, `format_currency` or `NumberFormat.currency`.
///
/// It is written the same in every language. An app that shows another order, or a currency without cents, writes its own.
///
/// ```
/// use scion_ui::prelude::money;
/// assert_eq!(money(120_450, "$"), "$1,204.50");
/// assert_eq!(money(-5, "€"), "-€0.05");
/// ```
#[must_use]
pub fn money(minor: i64, symbol: &str) -> String {
    let all = minor.unsigned_abs();
    let whole = (all / 100).to_string();
    let mut grouped = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{}{symbol}{grouped}.{:02}", if minor < 0 { "-" } else { "" }, all % 100)
}

#[cfg(test)]
mod tests {
    use super::money;

    #[test]
    fn every_amount_is_written_whole() {
        for (minor, text) in [(0, "$0.00"), (7, "$0.07"), (99_999, "$999.99"), (100_000, "$1,000.00"), (-120_450, "-$1,204.50"), (i64::MIN, "-$92,233,720,368,547,758.08")] {
            assert_eq!(money(minor, "$"), text);
        }
    }
}
