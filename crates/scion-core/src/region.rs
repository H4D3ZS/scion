//! How this phone's owner writes numbers, dates and times, and which day it is where they are.
//!
//! The host says it when the application starts, and again when it changes: the settings, midnight, and a landing in another time
//! zone. A test says it with [`set_region`] and [`set_today`]. [`region`] and [`today`] are plain values, to be read while a
//! screen is built. Once one of them has been read, a change has the tree built again over its own state
//! ([`Runtime::needs_restyle`](crate::Runtime::needs_restyle)), as when the phone goes dark: what is half typed and the page one
//! is on stay as they are, and every date and amount is written anew.
//!
//! What is typed is read by the same rules as what is shown is written by, so an amount goes from the screen into a field and
//! back:
//!
//! ```
//! use scion_core::region::{DateOrder, Region};
//!
//! let austria = Region { decimal: ',', grouping: Some('.'), ..Region::default() };
//! assert_eq!(austria.write_amount(123_450, 2), "1.234,50");
//! assert_eq!(austria.read_amount("1.234,50", 2), Some(123_450));
//! assert_eq!(austria.read_amount("1.800", 2), Some(180_000), "a thousand, and not almost two");
//!
//! let us = Region { is_24_hour: false, date_order: DateOrder::MonthDayYear, date_sign: '/', ..Region::default() };
//! assert_eq!(us.write_time(21 * 60 + 5), "9:05 PM");
//! assert_eq!(us.day_month_year(31, "December", 2026), "December 31, 2026");
//! ```
//!
//! Without a host, in a test or a headless run, it is [`Region::default`] and the day of the clock in UTC. The names of months and
//! days are the application's: it is written in one language, and the region says only in which order they stand.

use std::cell::Cell;

/// In which order a date is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateOrder {
    /// 31 December 2026.
    #[default]
    DayMonthYear,
    /// December 31, 2026.
    MonthDayYear,
    /// 2026 December 31.
    YearMonthDay,
}

impl DateOrder {
    /// The order of a system's pattern for a date, such as `dd.MM.y` or `M/d/y`: whichever letter is first.
    #[must_use]
    pub fn of_pattern(pattern: &str) -> Self {
        match pattern.chars().find(|c| matches!(c, 'd' | 'M' | 'L' | 'y' | 'u')) {
            Some('M' | 'L') => Self::MonthDayYear,
            Some('y' | 'u') => Self::YearMonthDay,
            _ => Self::DayMonthYear,
        }
    }
}

/// What the owner of the phone has chosen, or the place they live in has for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// The sign before the cents.
    pub decimal: char,
    /// The sign between thousands, where there is one.
    pub grouping: Option<char>,
    /// Whether only the last three figures are a group of three, and those before them go in twos: 12,34,567.
    pub groups_in_twos: bool,
    /// The day a week begins with, 0 being Monday and 6 being Sunday.
    pub first_weekday: u8,
    /// Whether the day has 24 hours, and not twice twelve.
    pub is_24_hour: bool,
    /// In which order a date is written.
    pub date_order: DateOrder,
    /// The sign between the parts of a date in figures.
    pub date_sign: char,
    /// How far the clock on the wall is ahead of UTC, in minutes. It is what it is now: summer time is in it.
    pub utc_offset_minutes: i32,
}

impl Default for Region {
    fn default() -> Self {
        Self {
            decimal: '.',
            grouping: Some(','),
            groups_in_twos: false,
            first_weekday: 0,
            is_24_hour: true,
            date_order: DateOrder::DayMonthYear,
            date_sign: '/',
            utc_offset_minutes: 0,
        }
    }
}

/// The noughts of the scripts that have figures of their own: the other nine follow each of them.
const NOUGHTS: [char; 7] = ['0', '\u{660}', '\u{6f0}', '\u{966}', '\u{9e6}', '\u{e50}', '\u{ff10}'];

/// Stands for the decimal sign of a region, and for the one of point and comma that is not it. No keyboard writes either.
const DECIMAL: char = '\u{1}';
const OTHER: char = '\u{2}';

/// The figure that `c` is, in any of the scripts that a keyboard of a phone writes.
fn figure(c: char) -> Option<char> {
    let value = NOUGHTS.iter().find_map(|nought| (c as u32).checked_sub(*nought as u32).filter(|value| *value < 10))?;
    char::from_digit(value, 10)
}

/// Whether `c` stands between thousands somewhere and is never a decimal sign.
fn is_only_grouping(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}' | '\'' | '\u{2019}' | '\u{66c}')
}

/// A number as it was typed: its sign, its whole figures and those after the decimal sign, all of them 0 to 9.
struct Typed {
    is_negative: bool,
    whole: String,
    decimals: String,
}

impl Region {
    /// `minor` with the signs of this region: 123450 with 2 `decimals` is `1,234.50`, and with none `123,450`.
    #[must_use]
    pub fn write_amount(self, minor: i64, decimals: u8) -> String {
        self.amount(minor, decimals, true)
    }

    /// The same without a sign between thousands, for a field that somebody goes on typing in.
    #[must_use]
    pub fn plain_amount(self, minor: i64, decimals: u8) -> String {
        self.amount(minor, decimals, false)
    }

    fn amount(self, minor: i64, decimals: u8, is_grouped: bool) -> String {
        let decimals = u32::from(decimals.min(9));
        let unit = 10u64.pow(decimals);
        let (whole, rest) = (minor.unsigned_abs() / unit, minor.unsigned_abs() % unit);
        let mut out = String::from(if minor < 0 { "-" } else { "" });
        let figures = whole.to_string();
        for (index, c) in figures.chars().enumerate() {
            let after = figures.len() - index;
            let is_edge = if self.groups_in_twos && after > 3 { (after - 3).is_multiple_of(2) } else { after.is_multiple_of(3) };
            if let Some(sign) = self.grouping.filter(|_| is_grouped && index > 0 && is_edge) {
                out.push(sign);
            }
            out.push(c);
        }
        if decimals > 0 {
            out.push(self.decimal);
            out.push_str(&format!("{rest:0width$}", width = decimals as usize));
        }
        out
    }

    /// What was typed as an amount, in the smallest unit: `1.234,50` with 2 `decimals` is 123450 where the comma is the decimal
    /// sign. `None` for what is not a number here, for one with more decimals than there are, and for one that is too large.
    #[must_use]
    pub fn read_amount(self, typed: &str, decimals: u8) -> Option<i64> {
        let typed = self.take_apart(typed)?;
        let decimals = usize::from(decimals.min(9));
        if typed.decimals.len() > decimals {
            return None;
        }
        let amount: i64 = format!("{}{:0<decimals$}", typed.whole, typed.decimals).parse().ok()?;
        Some(if typed.is_negative { -amount } else { amount })
    }

    /// What was typed as a number.
    #[must_use]
    pub fn read_number(self, typed: &str) -> Option<f64> {
        let Typed { is_negative, whole, decimals } = self.take_apart(typed)?;
        let number: f64 = format!("{whole}.{decimals}0").parse().ok()?;
        Some(if is_negative { -number } else { number })
    }

    /// What was typed as a number here, with what its signs are in the place of the signs: `1.800` is one number in Boston and
    /// another in Vienna. Every figure, space and slip of the finger stays.
    pub(crate) fn without_signs(self, typed: &str) -> String {
        let sign = |c: char| match c {
            _ if c == self.decimal => DECIMAL,
            '.' | ',' => OTHER,
            _ => c,
        };
        typed.chars().map(sign).collect()
    }

    /// The same with the signs of this region, so that it says here what it said there. The other way round of
    /// [`Self::without_signs`] in the same region.
    pub(crate) fn with_signs(self, kept: &str) -> String {
        let sign = |c: char| match c {
            DECIMAL => self.decimal,
            OTHER => if self.decimal == ',' { '.' } else { ',' },
            _ => c,
        };
        kept.chars().map(sign).collect()
    }

    fn take_apart(self, typed: &str) -> Option<Typed> {
        let typed = typed.trim();
        let (is_negative, typed) = typed.strip_prefix(['-', '\u{2212}']).map_or((false, typed), |rest| (true, rest));
        // The Arabic decimal sign is one wherever it is typed.
        let is_decimal = |c: char| c == self.decimal || c == '\u{66b}';
        let (whole, decimals) = typed.split_once(is_decimal).map_or((typed, None), |(whole, decimals)| (whole, Some(decimals)));
        let figures = |text: &str| text.chars().map(figure).collect::<Option<String>>();
        let decimals = figures(decimals.unwrap_or(""))?;

        // Between thousands stands one sign, always the same, and in its place.
        let is_grouping = |c: char| is_only_grouping(c) || Some(c) == self.grouping || (matches!(c, '.' | ',') && c != self.decimal);
        let sign = whole.chars().find(|c| is_grouping(*c));
        let groups: Vec<&str> = sign.map_or_else(|| vec![whole], |sign| whole.split(sign).collect());
        if let [first, between @ .., last] = groups.as_slice() {
            let middle = if self.groups_in_twos { 2 } else { 3 };
            let in_place = (1..=middle).contains(&first.chars().count()) && between.iter().all(|group| group.chars().count() == middle);
            if !in_place || last.chars().count() != 3 {
                return None;
            }
        }
        let whole = figures(&groups.concat())?;
        if whole.is_empty() && decimals.is_empty() {
            return None;
        }
        Some(Typed { is_negative, whole: if whole.is_empty() { "0".to_string() } else { whole }, decimals })
    }

    /// `12 Dec`, or `Dec 12`, with the name of the month as the application writes it.
    #[must_use]
    pub fn day_and_month(self, day: u32, month: &str) -> String {
        if self.date_order == DateOrder::DayMonthYear { format!("{day} {month}") } else { format!("{month} {day}") }
    }

    /// `12 December 2026`, `December 12, 2026` or `2026 December 12`.
    #[must_use]
    pub fn day_month_year(self, day: u32, month: &str, year: i32) -> String {
        match self.date_order {
            DateOrder::DayMonthYear => format!("{day} {month} {year}"),
            DateOrder::MonthDayYear => format!("{month} {day}, {year}"),
            DateOrder::YearMonthDay => format!("{year} {month} {day}"),
        }
    }

    /// `date` in figures: `31.12.2026`.
    #[must_use]
    pub fn write_date(self, date: CalendarDate) -> String {
        let (sign, CalendarDate { year, month, day }) = (self.date_sign, date);
        match self.date_order {
            DateOrder::DayMonthYear => format!("{day:02}{sign}{month:02}{sign}{year}"),
            DateOrder::MonthDayYear => format!("{month:02}{sign}{day:02}{sign}{year}"),
            DateOrder::YearMonthDay => format!("{year}{sign}{month:02}{sign}{day:02}"),
        }
    }

    /// The date that was typed in figures, with any sign between them. A year in front is one everywhere, and one of two figures
    /// is of this century. `None` for a day that there is not.
    #[must_use]
    pub fn read_date(self, typed: &str) -> Option<CalendarDate> {
        let figures: String = typed.trim().trim_end_matches('.').chars().map(|c| figure(c).unwrap_or(' ')).collect();
        let parts: Vec<&str> = figures.split_whitespace().collect();
        let &[first, second, third] = parts.as_slice() else { return None };
        let (year, month, day) = match self.date_order {
            _ if first.len() == 4 => (first, second, third),
            DateOrder::DayMonthYear => (third, second, first),
            DateOrder::MonthDayYear => (third, first, second),
            DateOrder::YearMonthDay => (first, second, third),
        };
        let year: i32 = match year.len() {
            2 => 2000 + year.parse::<i32>().ok()?,
            4 => year.parse().ok()?,
            _ => return None,
        };
        let date = CalendarDate::new(year, month.parse().ok()?, day.parse().ok()?);
        ((date.month, date.day) == (month.parse().ok()?, day.parse().ok()?)).then_some(date)
    }

    /// The time `minute` minutes after midnight: `21:05`, or `9:05 PM`.
    #[must_use]
    pub fn write_time(self, minute: u32) -> String {
        let (hour, minute) = (minute / 60 % 24, minute % 60);
        if self.is_24_hour {
            return format!("{hour:02}:{minute:02}");
        }
        let twelve = if hour.is_multiple_of(12) { 12 } else { hour % 12 };
        format!("{twelve}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
    }

    /// The minute of the day that was typed: `21:05`, `9.05 pm`, `9 PM`, `9h05`. Either way of counting is read everywhere.
    #[must_use]
    pub fn read_time(self, typed: &str) -> Option<u32> {
        let typed = typed.trim().to_lowercase();
        let end = typed.find(['a', 'p']).unwrap_or(typed.len());
        let half: String = typed[end..].chars().filter(|c| c.is_alphabetic()).collect();
        let is_pm = match half.as_str() {
            "" => None,
            "a" | "am" => Some(false),
            "p" | "pm" => Some(true),
            _ => return None,
        };
        let mut parts = typed[..end].trim().trim_end_matches('h').split([':', '.', 'h', '\u{66b}']);
        let number = |text: &str| -> Option<u32> { text.chars().map(figure).collect::<Option<String>>()?.parse().ok() };
        let (hour, minute) = (number(parts.next()?)?, parts.next().map_or(Some(0), number)?);
        let is_real = parts.next().is_none() && minute < 60 && if is_pm.is_some() { (1..=12).contains(&hour) } else { hour < 24 };
        let hour = is_pm.map_or(hour, |is_pm| hour % 12 + if is_pm { 12 } else { 0 });
        is_real.then_some(hour * 60 + minute)
    }

    /// Which column of a week a day stands in, for a `weekday` that counts from Monday.
    #[must_use]
    pub const fn column_of(self, weekday: u8) -> u8 {
        (weekday + 7 - self.first_weekday % 7) % 7
    }
}

/// A day of the calendar, without a time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate {
    /// Year (e.g. `2026`).
    pub year: i32,
    /// Month `1..=12`.
    pub month: u8,
    /// Day `1..=31`.
    pub day: u8,
}

impl CalendarDate {
    /// Builds a date, clamping month and day into range.
    #[must_use]
    pub fn new(year: i32, month: u8, day: u8) -> Self {
        let month = month.clamp(1, 12);
        let day = day.clamp(1, days_in_month(year, month));
        Self { year, month, day }
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    #[must_use]
    pub fn to_days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// Inverse of [`Self::to_days`].
    #[must_use]
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Self { year, month, day }
    }

    /// The date `n` days later (negative = earlier).
    #[must_use]
    pub fn add_days(self, n: i64) -> Self {
        Self::from_days(self.to_days() + n)
    }

    /// Weekday, `0 = Monday ..= 6 = Sunday`.
    #[must_use]
    pub fn weekday(self) -> u8 {
        // 1970-01-01 was a Thursday (index 3).
        ((self.to_days() + 3).rem_euclid(7)) as u8
    }

    /// Short weekday name (`"Mon"`).
    #[must_use]
    pub fn weekday_short(self) -> &'static str {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][usize::from(self.weekday())]
    }

    /// Short month name (`"Dec"`).
    #[must_use]
    pub fn month_short(self) -> &'static str {
        [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][usize::from(self.month - 1)]
    }

    /// Full month name (`"December"`).
    #[must_use]
    pub fn month_name(self) -> &'static str {
        [
            "January", "February", "March", "April", "May", "June", "July", "August",
            "September", "October", "November", "December",
        ][usize::from(self.month - 1)]
    }

    /// Number of days in this date's month (`28..=31`).
    #[must_use]
    pub fn month_len(self) -> u8 {
        days_in_month(self.year, self.month)
    }

    /// First day of the next or previous month (`delta = +1` or `-1`).
    #[must_use]
    pub fn add_months(self, delta: i32) -> Self {
        let total = self.year * 12 + i32::from(self.month - 1) + delta;
        let year = total.div_euclid(12);
        let month = (total.rem_euclid(12) + 1) as u8;
        Self::new(year, month, 1)
    }

    /// Medium display string (`"Wed, Dec 9, 2026"`).
    #[must_use]
    pub fn display(self) -> String {
        format!(
            "{}, {} {}, {}",
            self.weekday_short(),
            self.month_short(),
            self.day,
            self.year
        )
    }
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
    }
}

impl crate::Restore for CalendarDate {
    fn save(&self) -> String {
        self.to_days().to_string()
    }
    fn restore(saved: &str) -> Option<Self> {
        saved.parse().ok().map(Self::from_days)
    }
}

thread_local! {
    static REGION: Cell<Region> = const { Cell::new(NEUTRAL) };
    /// The day a test, or a host without a clock, says it is.
    static PINNED: Cell<Option<CalendarDate>> = const { Cell::new(None) };
    /// Whether anybody asked. Nothing is built again for an application that shows no date and no amount.
    static WAS_READ: Cell<bool> = const { Cell::new(false) };
    /// What a tree was last built with, and how many times that changed.
    static SEEN: Cell<Option<(Region, CalendarDate, u32)>> = const { Cell::new(None) };
}

/// [`Region::default`], for a place that has to be const.
const NEUTRAL: Region = Region {
    decimal: '.',
    grouping: Some(','),
    groups_in_twos: false,
    first_weekday: 0,
    is_24_hour: true,
    date_order: DateOrder::DayMonthYear,
    date_sign: '/',
    utc_offset_minutes: 0,
};

/// How the owner of this phone writes numbers, dates and times. Read it while a screen is built, and it is built again when they
/// change it.
#[must_use]
pub fn region() -> Region {
    WAS_READ.set(true);
    REGION.get()
}

/// Which day it is where the phone is. Read it while a screen is built, and it is built again at midnight.
#[must_use]
pub fn today() -> CalendarDate {
    WAS_READ.set(true);
    the_day()
}

/// The minute of the day where the phone is, as the clock on the wall has it now. Nothing is built again when it moves on.
#[must_use]
pub fn minute_of_the_day() -> u32 {
    seconds_here().map_or(0, |seconds| (seconds.rem_euclid(86_400) / 60) as u32)
}

/// Says how numbers, dates and times are written here, for a host and for a test. The host flushes its frame after it, or asks for
/// one, so that what shows a date is built again.
pub fn set_region(region: Region) {
    REGION.set(region);
}

/// Says that it is `day`, whatever the clock says, or gives the clock its say again. For a test, a picture, and a host that has
/// no clock.
pub fn set_today(day: Option<CalendarDate>) {
    PINNED.set(day);
}

/// Seconds since the start of 1970 on the clock on the wall.
fn seconds_here() -> Option<i64> {
    // A `wasm32` guest has no clock, and asking for one is a panic.
    if cfg!(target_family = "wasm") {
        return None;
    }
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_secs() as i64 + i64::from(REGION.get().utc_offset_minutes) * 60)
}

fn the_day() -> CalendarDate {
    const NO_CLOCK: CalendarDate = CalendarDate { year: 2027, month: 1, day: 1 };
    PINNED.get().or_else(|| seconds_here().map(|seconds| CalendarDate::from_days(seconds.div_euclid(86_400)))).unwrap_or(NO_CLOCK)
}

/// How many times what [`region`] and [`today`] say has changed on this thread. A tree keeps the number it was built with.
pub(crate) fn generation() -> u32 {
    let now = (REGION.get(), the_day());
    match SEEN.get() {
        Some((region, day, generation)) if (region, day) == now => generation,
        seen => {
            let generation = seen.map_or(0, |(_, _, generation)| generation.wrapping_add(1));
            SEEN.set(Some((now.0, now.1, generation)));
            generation
        }
    }
}

/// Whether a tree that was built with `generation` says something about a day or a region that is not the one it is now.
pub(crate) fn is_out_of_date(generation_of_tree: u32) -> bool {
    WAS_READ.get() && generation() != generation_of_tree
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: Region = Region { is_24_hour: false, first_weekday: 6, date_order: DateOrder::MonthDayYear, ..NEUTRAL };
    const AUSTRIA: Region = Region { decimal: ',', grouping: Some('.'), date_sign: '.', ..NEUTRAL };
    const FRANCE: Region = Region { decimal: ',', grouping: Some('\u{202f}'), ..NEUTRAL };
    const SWITZERLAND: Region = Region { grouping: Some('\u{2019}'), date_sign: '.', ..NEUTRAL };
    const INDIA: Region = Region { groups_in_twos: true, date_order: DateOrder::DayMonthYear, ..NEUTRAL };
    const EVERY: [Region; 5] = [US, AUSTRIA, FRANCE, SWITZERLAND, INDIA];

    #[test]
    fn an_amount_is_written_as_one_writes_it_here() {
        assert_eq!(US.write_amount(123_456_789, 2), "1,234,567.89");
        assert_eq!(AUSTRIA.write_amount(-123_450, 2), "-1.234,50");
        assert_eq!(FRANCE.write_amount(123_456_700, 2), "1\u{202f}234\u{202f}567,00");
        assert_eq!(INDIA.write_amount(123_456_789, 2), "12,34,567.89");
        assert_eq!((INDIA.write_amount(12_345, 0).as_str(), US.write_amount(5, 2).as_str()), ("12,345", "0.05"));
        assert_eq!(US.write_amount(i64::MIN, 0), "-9,223,372,036,854,775,808");
        assert_eq!(AUSTRIA.plain_amount(123_450, 2), "1234,50");
    }

    #[test]
    fn what_is_written_is_read_again() {
        for region in EVERY {
            for amount in [0, 5, 99, 100, 1_250, 99_999, 100_000, 12_345_678, -8_294_000, 987_654_321_012] {
                for decimals in [0, 2, 3] {
                    assert_eq!(region.read_amount(&region.write_amount(amount, decimals), decimals), Some(amount), "{region:?}");
                    assert_eq!(region.read_amount(&region.plain_amount(amount, decimals), decimals), Some(amount), "{region:?}");
                }
            }
            for minute in 0..1_440 {
                assert_eq!(region.read_time(&region.write_time(minute)), Some(minute), "{region:?}");
            }
            for days in (0..40_000).step_by(37) {
                let date = CalendarDate::from_days(days);
                assert_eq!(region.read_date(&region.write_date(date)), Some(date), "{region:?}");
            }
        }
    }

    #[test]
    fn what_is_typed_means_what_it_means_here() {
        assert_eq!((AUSTRIA.read_amount("12,50", 2), AUSTRIA.read_amount("1.800", 2)), (Some(1_250), Some(180_000)));
        assert_eq!((US.read_amount("1,800", 2), US.read_amount("12.5", 2)), (Some(180_000), Some(1_250)));
        assert_eq!((US.read_amount(",5", 2), US.read_amount(".5", 2), US.read_amount("7.", 2)), (None, Some(50), Some(700)));
        assert_eq!(FRANCE.read_amount("1 234 567,8", 2), Some(123_456_780), "with the space that a keyboard has");
        assert_eq!(SWITZERLAND.read_amount("1'234.50", 2), Some(123_450));
        assert_eq!(US.read_amount("\u{661}\u{662}\u{66b}\u{665}", 2), Some(1_250), "Arabic figures");
        assert_eq!(INDIA.read_amount("12,34,567", 0), Some(1_234_567));
        assert_eq!(US.read_amount("\u{2212}3", 2), Some(-300));
        assert_eq!((AUSTRIA.read_number("0,25"), US.read_number("1,000.5")), (Some(0.25), Some(1_000.5)));
    }

    #[test]
    fn what_is_not_a_number_here_is_refused_and_not_guessed_at() {
        for typed in ["", " ", "-", ".", ",", "six", "1e3", "inf", "NaN", "$5", "1.2.3", "12.345", "1,23", "12,34,567", "1,,234", ",234", "1 234,567", "99999999999999999999"] {
            assert_eq!(US.read_amount(typed, 2), None, "`{typed}`");
        }
        assert_eq!(AUSTRIA.read_amount("12.50", 2), None, "a thousand has three figures after the sign");
        assert_eq!(US.read_amount("12.5", 0), None, "yen have no cents");
    }

    #[test]
    fn a_number_that_is_kept_says_the_same_in_another_region() {
        let typed = ["1.800", "1,800", "12.50", "12,50", "7.", "7,", ".5", "-1,234.5", "1.234,5", "12 500", "1'000", "", "-", "abc, d.", "1.2.3"];
        for here in EVERY {
            for text in typed {
                assert_eq!(here.with_signs(&here.without_signs(text)), text, "{here:?}: the same region leaves it as it is");
                for there in EVERY.into_iter().filter(|there| there.groups_in_twos == here.groups_in_twos) {
                    let kept = there.with_signs(&here.without_signs(text));
                    assert_eq!(there.read_number(&kept), here.read_number(text), "{text} is {kept}: {here:?} {there:?}");
                    assert_eq!(there.read_amount(&kept, 2), here.read_amount(text, 2), "{text} is {kept}: {here:?} {there:?}");
                }
            }
            // Where thousands are grouped in another way a number may be refused. It is never another one.
            for text in ["12,34,567", "12.34.567", "1,234,567", "1.234.567", "123,456", "123.456", "1,234", "1.234"] {
                for there in EVERY {
                    let (was, is) = (here.read_number(text), there.read_number(&there.with_signs(&here.without_signs(text))));
                    assert!(is == was || was.is_none() || is.is_none() && there.groups_in_twos != here.groups_in_twos, "{text} was {was:?} and is {is:?}: {here:?} {there:?}");
                }
            }
            let filled = here.plain_amount(123_456_789, 2);
            for there in EVERY {
                assert_eq!(there.with_signs(&here.without_signs(&filled)), there.plain_amount(123_456_789, 2), "a field that was filled in: {here:?} {there:?}");
            }
        }
    }

    #[test]
    fn a_date_stands_in_the_order_it_has_here() {
        let date = CalendarDate::new(2026, 12, 31);
        assert_eq!((AUSTRIA.write_date(date).as_str(), US.write_date(date).as_str()), ("31.12.2026", "12/31/2026"));
        assert_eq!((US.day_and_month(31, "Dec").as_str(), AUSTRIA.day_and_month(31, "Dec").as_str()), ("Dec 31", "31 Dec"));
        assert_eq!(Region { date_order: DateOrder::YearMonthDay, ..US }.day_month_year(31, "December", 2026), "2026 December 31");
        assert_eq!((US.read_date("12/31/26"), AUSTRIA.read_date("31. 12. 2026")), (Some(date), Some(date)));
        assert_eq!(AUSTRIA.read_date("2026-12-31"), Some(date), "the year in front is a year everywhere");
        for wrong in ["31/12/2026", "2/30/2027", "12/31", "0/1/2027", "1/1/123", "tomorrow"] {
            assert_eq!(US.read_date(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_order_is_the_one_of_the_systems_pattern() {
        for (pattern, order) in [("d.M.y", DateOrder::DayMonthYear), ("M/d/y", DateOrder::MonthDayYear), ("y-MM-dd", DateOrder::YearMonthDay), ("", DateOrder::DayMonthYear)] {
            assert_eq!(DateOrder::of_pattern(pattern), order, "{pattern}");
        }
    }

    #[test]
    fn a_time_is_read_either_way() {
        assert_eq!((US.write_time(0).as_str(), US.write_time(12 * 60).as_str(), US.write_time(23 * 60 + 45).as_str()), ("12:00 AM", "12:00 PM", "11:45 PM"));
        for (typed, minute) in [("9:30", 570), ("21.05", 1_265), ("9 pm", 1_260), ("9:05 P.M.", 1_265), ("12 am", 0), ("7h15", 435), ("7h", 420)] {
            assert_eq!(AUSTRIA.read_time(typed), Some(minute), "{typed}");
        }
        for wrong in ["", "24:00", "9:60", "13 pm", "0 am", "9:1:2", "noon"] {
            assert_eq!(US.read_time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_week_begins_where_it_begins_here() {
        assert_eq!((US.column_of(6), US.column_of(0), US.column_of(5)), (0, 1, 6));
        assert_eq!((AUSTRIA.column_of(0), AUSTRIA.column_of(6)), (0, 6));
        assert_eq!(Region { first_weekday: 5, ..US }.column_of(5), 0, "Saturday, as in Egypt");
    }

    #[test]
    fn whoever_shows_a_day_is_built_again_at_midnight_and_nobody_else() {
        let day = CalendarDate::new(2026, 12, 31);
        set_today(Some(day));
        let mut rt = crate::Runtime::new();
        rt.build(|cx| cx.view(|_| {}).id());
        set_today(Some(day.add_days(1)));
        assert!(!rt.needs_restyle(), "nobody asked which day it is");

        let mut rt = crate::Runtime::new();
        let app = |rt: &mut crate::Runtime| {
            rt.build(|cx| {
                let typed = cx.use_state(String::new());
                let shown = cx.text(today().day.to_string()).id();
                (typed, shown)
            })
        };
        let (typed, _) = app(&mut rt);
        rt.flush_mutations();
        typed.set("half a no".into());
        assert!(!rt.needs_restyle());
        set_today(Some(day.add_days(2)));
        assert!(rt.needs_restyle());
        let mut next = rt.successor();
        let (again, shown) = app(&mut next);
        assert_eq!((again.get_untracked().as_str(), next.get_node(shown).and_then(|n| n.text.clone()).as_deref()), ("half a no", Some("2")));
        assert!(!next.needs_restyle(), "once");

        set_region(Region { decimal: ',', ..Region::default() });
        assert!(next.needs_restyle(), "and for another way of writing");
        set_region(Region::default());
        set_today(None);
    }

    #[test]
    fn the_day_is_the_one_on_the_wall() {
        set_today(None);
        let at = |minutes| {
            set_region(Region { utc_offset_minutes: minutes, ..Region::default() });
            (today(), minute_of_the_day())
        };
        let (utc, minute) = at(0);
        // Fourteen hours ahead and ten behind are never the same day.
        let ((ahead, _), (behind, there)) = (at(14 * 60), at(-10 * 60));
        assert_eq!(behind.add_days(1), ahead);
        assert!(utc == ahead || utc == behind);
        assert!((minute + 14 * 60 - there) % 1_440 <= 1, "{minute} here and {there} there");
        set_region(Region::default());
    }
}
