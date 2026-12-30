//! The times of Google, `2026-12-30T09:17:15.028Z`, without a library for calendars.

/// Milliseconds since 1970. Google writes UTC with a `Z`; anything else is not read.
pub(super) fn parse(text: &str) -> Option<u64> {
    let (date, clock) = text.strip_suffix('Z')?.split_once('T')?;
    let [year, month, day] = numbers(date, '-')?;
    let (clock, part) = clock.split_once('.').unwrap_or((clock, "0"));
    let [hour, minute, second] = numbers(clock, ':')?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms: u64 = format!("{part:0<3}").get(..3)?.parse().ok()?;
    // Years that begin in March, so that the day that is there only sometimes is the last one.
    let (year, month) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    let since = days.checked_sub(719_468)?;
    Some(((since * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + ms)
}

fn numbers(text: &str, by: char) -> Option<[u64; 3]> {
    let mut parts = text.split(by).map(|part| part.parse::<u64>().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_is_the_calendar() {
        for (text, ms) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T12:00:00Z", 951_825_600_000),
            ("2026-12-30T09:17:15.028Z", 1_798_622_235_028),
            ("2028-02-29T23:59:59.9Z", 1_835_481_599_900),
            ("2100-03-01T00:00:00.123456789Z", 4_107_542_400_123),
        ] {
            assert_eq!(parse(text), Some(ms), "{text}");
        }
        for wrong in ["", "2026-12-30", "2026-12-30T09:17:15", "2026-13-30T09:17:15Z", "2026-12-30T09:17:15+01:00", "1969-12-31T00:00:00Z", "2026-12-30T09:17:15.Z"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }
}
