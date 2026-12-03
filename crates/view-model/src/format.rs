//! Shared size, count, date and relative-time formatters.

/// The largest numeric value a numeric format prints.
pub const NUMERIC_LIMIT: f64 = 1e15;

/// Formats one value for one format (Requirement 20.5).
pub fn apply(format: &ColumnFormat, value: &CellValue<'_>, at: FormatTime<'_>) -> Formatted {
    match format {
        ColumnFormat::Text => Formatted::Text(plain(value, at.zone)),
        ColumnFormat::Size => match value {
            CellValue::Bytes(bytes) => Formatted::Text(size(*bytes)),
            CellValue::Number(number) if *number >= 0.0 => Formatted::Text(size(*number as u64)),
            other => Formatted::Misfit(plain(other, at.zone)),
        },
        ColumnFormat::Count => match value {
            CellValue::Count(count) => Formatted::Text(match count.cut {
                true => format!("{}+", group_digits(u64::from(count.n))),
                false => group_digits(u64::from(count.n)),
            }),
            CellValue::Number(number)
                if *number >= 0.0 && number.fract() == 0.0 && *number < NUMERIC_LIMIT =>
            {
                Formatted::Text(group_digits(*number as u64))
            }
            other => Formatted::Misfit(plain(other, at.zone)),
        },
        ColumnFormat::Date => match value {
            CellValue::Time(time) => Formatted::Text(date(*time, at.zone)),
            CellValue::Number(number) => Formatted::Text(date(*number as i64, at.zone)),
            other => Formatted::Misfit(plain(other, at.zone)),
        },
        ColumnFormat::Day => match value {
            CellValue::Time(time) => Formatted::Text(day(*time, at.zone)),
            CellValue::Number(number) => Formatted::Text(day(*number as i64, at.zone)),
            other => Formatted::Misfit(plain(other, at.zone)),
        },
        ColumnFormat::Relative => match value {
            CellValue::Time(time) => Formatted::Text(relative(*time, at.now_ms)),
            CellValue::Number(number) => Formatted::Text(relative(*number as i64, at.now_ms)),
            other => Formatted::Misfit(plain(other, at.zone)),
        },
        ColumnFormat::Number { decimals } => match value.as_number() {
            Some(value_number) => match number(value_number, *decimals) {
                Some(text) => Formatted::Text(text),
                None => Formatted::Misfit(plain(value, at.zone)),
            },
            None => Formatted::Misfit(plain(value, at.zone)),
        },
        ColumnFormat::Money { currency } => match value {
            CellValue::Number(number) => match money(*number, *currency) {
                Some(text) => Formatted::Text(text),
                None => Formatted::Misfit(plain(value, at.zone)),
            },
            other => Formatted::Misfit(plain(other, at.zone)),
        },
        ColumnFormat::Percent => match value {
            CellValue::Number(number) => match percent(*number) {
                Some(text) => Formatted::Text(text),
                None => Formatted::Misfit(plain(value, at.zone)),
            },
            other => Formatted::Misfit(plain(other, at.zone)),
        },
    }
}

/// The render time a format uses.
#[derive(Clone, Copy)]
pub struct FormatTime<'a> {
    /// The zone for dates.
    pub zone: &'a dyn ZoneOffsets,
    /// The render time in epoch milliseconds.
    pub now_ms: i64,
}

/// A formatted cell, or the plain text and the reason the format did not fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Formatted {
    /// The formatted text.
    Text(String),
    /// The plain text of a value the format does not accept.
    Misfit(String),
}

/// `1,234.5`: grouped integer part, at most `decimals` fraction digits.
pub fn number(value: f64, decimals: u8) -> Option<String> {
    scale(value, decimals, false)
}

/// An amount with exactly two fraction digits and an optional code.
///
/// A currency with a well-known symbol is written the way its readers expect:
/// `$1,234.50`, `€1,234.50`, and for `INR` the Indian grouping `₹1,11,176.00`.
/// Any other code follows the amount: `1,234.50 CHF`.
pub fn money(value: f64, currency: Option<Currency>) -> Option<String> {
    let text = scale(value, 2, true)?;
    let Some(currency) = currency else {
        return Some(text);
    };
    let Some(symbol) = currency_symbol(currency.as_str()) else {
        return Some(format!("{text} {}", currency.as_str()));
    };
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest.to_owned()),
        None => ("", text),
    };
    let digits = if currency.as_str() == "INR" {
        indian_grouping(&digits)
    } else {
        digits
    };
    Some(format!("{sign}{symbol}{digits}"))
}

/// The symbol written before an amount in a well-known currency.
fn currency_symbol(code: &str) -> Option<&'static str> {
    Some(match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "INR" => "₹",
        "JPY" => "¥",
        _ => return None,
    })
}

/// Regroups `1,234,567.00` as `12,34,567.00`: the last three digits, then pairs.
fn indian_grouping(grouped: &str) -> String {
    let (int, frac) = grouped
        .split_once('.')
        .map_or((grouped, None), |(int, frac)| (int, Some(frac)));
    let digits: String = int.chars().filter(char::is_ascii_digit).collect();
    let mut out = String::new();
    if digits.len() <= 3 {
        out.push_str(&digits);
    } else {
        let (head, tail) = digits.split_at(digits.len() - 3);
        let lead = head.len() % 2;
        if lead == 1 {
            out.push_str(&head[..1]);
        }
        for pair in head.as_bytes()[lead..].chunks(2) {
            if !out.is_empty() {
                out.push(',');
            }
            out.push_str(std::str::from_utf8(pair).unwrap_or(""));
        }
        out.push(',');
        out.push_str(tail);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// A fraction shown as a percentage with at most one fraction digit.
pub fn percent(value: f64) -> Option<String> {
    scale(value * 100.0, 1, false).map(|text| format!("{text}%"))
}

fn scale(value: f64, digits: u8, keep_trailing_zeros: bool) -> Option<String> {
    if !value.is_finite() || value.abs() >= NUMERIC_LIMIT {
        return None;
    }
    let factor = 10u128.pow(u32::from(digits));
    let scaled = (value.abs() * factor as f64).round() as u128;
    let integer = scaled / factor;
    let fraction = scaled % factor;
    let negative = value.is_sign_negative() && scaled != 0;
    let mut text = group_digits(u64::try_from(integer).ok()?);
    if digits > 0 && (keep_trailing_zeros || fraction != 0) {
        let mut digits_text = format!("{fraction:0width$}", width = usize::from(digits));
        if !keep_trailing_zeros {
            while digits_text.ends_with('0') {
                digits_text.pop();
            }
        }
        text.push('.');
        text.push_str(&digits_text);
    }
    if negative {
        text.insert(0, '-');
    }
    Some(text)
}

/// Parses the output of the numeric formats back to the printed number.
pub fn parse_grouped(text: &str) -> Option<f64> {
    let text = text.trim();
    let text = text.strip_suffix('%').unwrap_or(text);
    let text = text.strip_suffix('+').unwrap_or(text);
    let token = text.split_whitespace().next()?;
    let (sign, token) = match token.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", token),
    };
    let token = ["$", "€", "£", "₹", "¥"]
        .iter()
        .find_map(|symbol| token.strip_prefix(symbol))
        .unwrap_or(token);
    let token = format!("{sign}{}", token.replace(',', ""));
    if token.is_empty() {
        return None;
    }
    token.parse().ok()
}

fn plain(value: &CellValue<'_>, zone: &dyn ZoneOffsets) -> String {
    match value {
        CellValue::Text(text) => (*text).to_owned(),
        CellValue::Number(number) => number_text(*number),
        CellValue::Bool(value) => value.to_string(),
        CellValue::Time(time) => date(*time, zone),
        CellValue::List(items) => items.join(", "),
        CellValue::Bytes(bytes) => bytes.to_string(),
        CellValue::Count(count) => count.n.to_string(),
        CellValue::Kind(kind) => kind.to_string(),
    }
}

fn number_text(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        format!("{}", number as i64)
    } else {
        format!("{number}")
    }
}

use crate::template::{ColumnFormat, Currency};
use crate::value::CellValue;

const UNITS: [(&str, u128); 6] = [
    ("kB", 1_000),
    ("MB", 1_000_000),
    ("GB", 1_000_000_000),
    ("TB", 1_000_000_000_000),
    ("PB", 1_000_000_000_000_000),
    ("EB", 1_000_000_000_000_000_000),
];

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 86_400_000;
const MONTH_MS: u128 = 2_629_800_000;
const YEAR_MS: u128 = 31_557_600_000;

/// File size in decimal (SI) units: `0 B`, `999 B`, `1.0 kB`, `12.4 MB`, `123 MB`.
pub fn size(bytes: u64) -> String {
    if bytes < 1_000 {
        return format!("{bytes} B");
    }

    let bytes = u128::from(bytes);
    let mut index = 0;
    while index + 1 < UNITS.len() && bytes >= UNITS[index + 1].1 {
        index += 1;
    }

    let (unit, factor) = UNITS[index];
    let tenths = round_div(bytes * 10, factor);

    if tenths < 1_000 {
        return format!("{}.{} {unit}", tenths / 10, tenths % 10);
    }

    let whole = round_div(bytes, factor);
    if whole >= 1_000
        && let Some((next_unit, next_factor)) = UNITS.get(index + 1)
    {
        let next_tenths = round_div(bytes * 10, *next_factor);
        return format!("{}.{} {next_unit}", next_tenths / 10, next_tenths % 10);
    }

    format!("{whole} {unit}")
}

fn round_div(numerator: u128, denominator: u128) -> u128 {
    (numerator + denominator / 2) / denominator
}

/// Formats a number with ASCII commas every three digits, for example `1,234,567`.
pub fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let length = digits.len();
    let mut grouped = String::with_capacity(length + length / 3);

    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (length - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(character);
    }

    grouped
}

/// Formats a count with the English singular or plural form of `noun`.
pub fn count(n: u64, noun: &str) -> String {
    let noun = noun.trim();
    let number = group_digits(n);

    if noun.is_empty() {
        return number;
    }
    if n == 1 {
        return format!("{number} {noun}");
    }

    format!("{number} {}", plural(noun))
}

fn plural(noun: &str) -> String {
    if noun.ends_with("ch")
        || noun.ends_with("sh")
        || noun.ends_with('s')
        || noun.ends_with('x')
        || noun.ends_with('z')
    {
        return format!("{noun}es");
    }

    let bytes = noun.as_bytes();
    if bytes.len() >= 2
        && bytes[bytes.len() - 1] == b'y'
        && is_ascii_consonant(bytes[bytes.len() - 2])
    {
        return format!("{}ies", &noun[..noun.len() - 1]);
    }

    format!("{noun}s")
}

fn is_ascii_consonant(byte: u8) -> bool {
    byte.is_ascii_alphabetic()
        && !matches!(byte.to_ascii_lowercase(), b'a' | b'e' | b'i' | b'o' | b'u')
}

/// An offset from UTC in effect at an instant.
pub trait ZoneOffsets {
    /// Returns the local offset in minutes at `utc_ms`.
    fn offset_minutes_at(&self, utc_ms: i64) -> i32;
}

/// A constant offset, clamped to plus or minus 18 hours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FixedOffset(i32);

impl FixedOffset {
    /// The largest accepted offset, in minutes.
    pub const MAX_MINUTES: i32 = 18 * 60;

    /// UTC, a zero offset.
    pub const UTC: Self = Self(0);

    /// Creates an offset clamped to [`Self::MAX_MINUTES`].
    pub fn new(minutes: i32) -> Self {
        Self(minutes.clamp(-Self::MAX_MINUTES, Self::MAX_MINUTES))
    }

    /// The stored offset in minutes.
    pub fn minutes(self) -> i32 {
        self.0
    }
}

impl Default for FixedOffset {
    fn default() -> Self {
        Self::UTC
    }
}

impl ZoneOffsets for FixedOffset {
    fn offset_minutes_at(&self, _utc_ms: i64) -> i32 {
        self.0
    }
}

/// ISO-style local date and time: `2026-11-23 14:05`.
pub fn date(ms: i64, zone: &dyn ZoneOffsets) -> String {
    let offset_ms = i64::from(zone.offset_minutes_at(ms)) * 60_000;
    let local = ms.saturating_add(offset_ms);
    let days = local.div_euclid(DAY_MS as i64);
    let millis_of_day = local.rem_euclid(DAY_MS as i64);
    let hour = millis_of_day / HOUR_MS as i64;
    let minute = (millis_of_day % HOUR_MS as i64) / MINUTE_MS as i64;
    let (year, month, day) = civil_from_days(days);

    let year = if (0..=9_999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:04}", year.unsigned_abs())
    } else {
        format!("{year:04}")
    };

    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// A calendar day in the zone, without the time: `4 Nov 2026`.
pub fn day(ms: i64, zone: &dyn ZoneOffsets) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let offset_ms = i64::from(zone.offset_minutes_at(ms)) * 60_000;
    let local = ms.saturating_add(offset_ms);
    let (year, month, day) = civil_from_days(local.div_euclid(DAY_MS as i64));
    let name = MONTHS[(month.clamp(1, 12) - 1) as usize];
    format!("{day} {name} {year}")
}

/// Howard Hinnant's `civil_from_days`: proleptic Gregorian date from days since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };

    (
        if month <= 2 { year + 1 } else { year },
        month as u32,
        day as u32,
    )
}

/// `just now`, `5 minutes ago` or `in 3 days`.
pub fn relative(ms: i64, now: i64) -> String {
    let difference = now.saturating_sub(ms);
    let magnitude = difference.unsigned_abs();

    if magnitude < 45_000 {
        return "just now".to_owned();
    }

    let parts = relative_parts(magnitude);
    let counted = count(parts.count, parts.noun);

    if difference < 0 {
        format!("in {counted}")
    } else {
        format!("{counted} ago")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RelativeParts {
    rank: u8,
    count: u64,
    noun: &'static str,
}

fn relative_parts(magnitude: u64) -> RelativeParts {
    let minutes = || rounded(magnitude, u128::from(MINUTE_MS));
    let hours = || rounded(magnitude, u128::from(HOUR_MS));
    let days = || rounded(magnitude, u128::from(DAY_MS));
    let months = || rounded(magnitude, MONTH_MS);
    let years = || rounded(magnitude, YEAR_MS).max(1);

    if magnitude < 90_000 {
        RelativeParts {
            rank: 1,
            count: 1,
            noun: "minute",
        }
    } else if magnitude < 45 * MINUTE_MS {
        RelativeParts {
            rank: 1,
            count: minutes(),
            noun: "minute",
        }
    } else if magnitude < 90 * MINUTE_MS {
        RelativeParts {
            rank: 2,
            count: 1,
            noun: "hour",
        }
    } else if magnitude < 22 * HOUR_MS {
        RelativeParts {
            rank: 2,
            count: hours(),
            noun: "hour",
        }
    } else if magnitude < 36 * HOUR_MS {
        RelativeParts {
            rank: 3,
            count: 1,
            noun: "day",
        }
    } else if magnitude < 26 * DAY_MS {
        RelativeParts {
            rank: 3,
            count: days(),
            noun: "day",
        }
    } else if magnitude < 46 * DAY_MS {
        RelativeParts {
            rank: 4,
            count: 1,
            noun: "month",
        }
    } else if magnitude < 320 * DAY_MS {
        RelativeParts {
            rank: 4,
            count: months(),
            noun: "month",
        }
    } else {
        RelativeParts {
            rank: 5,
            count: years(),
            noun: "year",
        }
    }
}

fn rounded(magnitude: u64, divisor: u128) -> u64 {
    u64::try_from(round_div(u128::from(magnitude), divisor)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn size_examples_match_the_design_table() {
        let cases = [
            (0, "0 B"),
            (999, "999 B"),
            (1_000, "1.0 kB"),
            (1_049, "1.0 kB"),
            (1_050, "1.1 kB"),
            (999_499, "999 kB"),
            (999_950, "1.0 MB"),
            (1_234_567, "1.2 MB"),
            (123_000_000, "123 MB"),
            (u64::MAX, "18.4 EB"),
        ];

        for (bytes, expected) in cases {
            assert_eq!(size(bytes), expected, "{bytes}");
        }
    }

    #[test]
    fn group_digits_and_counts() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1_000), "1,000");
        assert_eq!(group_digits(1_234_567), "1,234,567");

        assert_eq!(count(1, "item"), "1 item");
        assert_eq!(count(2, "item"), "2 items");
        assert_eq!(count(2, "city"), "2 cities");
        assert_eq!(count(2, "box"), "2 boxes");
        assert_eq!(count(2, "class"), "2 classes");
        assert_eq!(count(2, "day"), "2 days");
        assert_eq!(count(2, "key"), "2 keys");
        assert_eq!(count(2, "  "), "2");
    }

    #[test]
    fn date_formats_utc_and_offsets() {
        assert_eq!(date(0, &FixedOffset::UTC), "1970-01-01 00:00");
        assert_eq!(date(0, &FixedOffset::new(60)), "1970-01-01 01:00");
        assert_eq!(date(0, &FixedOffset::new(-60)), "1969-12-31 23:00");
        assert_eq!(
            date(1_702_742_700_000, &FixedOffset::UTC),
            "2023-12-16 16:05"
        );
    }

    #[test]
    fn date_handles_years_outside_the_four_digit_range() {
        let year_zero = days_from_civil(0, 1, 1) * DAY_MS as i64;
        assert_eq!(date(year_zero, &FixedOffset::UTC), "0000-01-01 00:00");

        let before_zero = days_from_civil(-1, 12, 31) * DAY_MS as i64;
        assert_eq!(date(before_zero, &FixedOffset::UTC), "-0001-12-31 00:00");

        let after_four_digits = days_from_civil(10_000, 1, 1) * DAY_MS as i64;
        assert_eq!(
            date(after_four_digits, &FixedOffset::UTC),
            "10000-01-01 00:00"
        );
    }

    #[test]
    fn fixed_offsets_clamp() {
        assert_eq!(FixedOffset::new(2_000).minutes(), 1_080);
        assert_eq!(FixedOffset::new(-2_000).minutes(), -1_080);
        assert_eq!(FixedOffset::default(), FixedOffset::UTC);
    }

    #[test]
    fn relative_thresholds() {
        assert_eq!(relative(0, 44_999), "just now");
        assert_eq!(relative(0, 45_000), "1 minute ago");
        assert_eq!(relative(0, 90_000), "2 minutes ago");
        assert_eq!(relative(0, (45 * MINUTE_MS) as i64), "1 hour ago");
        assert_eq!(relative(0, (90 * MINUTE_MS) as i64), "2 hours ago");
        assert_eq!(relative(0, (22 * HOUR_MS) as i64), "1 day ago");
        assert_eq!(relative(0, (36 * HOUR_MS) as i64), "2 days ago");
        assert_eq!(relative(0, (26 * DAY_MS) as i64), "1 month ago");
        assert_eq!(relative(0, (46 * DAY_MS) as i64), "2 months ago");
        assert_eq!(relative(0, (320 * DAY_MS) as i64), "1 year ago");

        assert_eq!(relative(45_000, 0), "in 1 minute");
    }

    #[test]
    fn date_and_relative_are_total() {
        for instant in [i64::MIN, -1, 0, 1, i64::MAX] {
            for offset in [-1_080, 0, 1_080] {
                let _ = date(instant, &FixedOffset::new(offset));
            }
            let _ = relative(instant, i64::MIN);
            let _ = relative(instant, i64::MAX);
        }
    }

    fn parse_size(text: &str) -> (usize, f64) {
        let (number, unit) = text.rsplit_once(' ').expect("size has a unit");
        (
            unit_rank(unit),
            number.parse::<f64>().expect("size is numeric"),
        )
    }

    fn parse_size_exact(text: &str) -> (usize, u128, bool) {
        let (number, unit) = text.rsplit_once(' ').expect("size has a unit");
        let rank = unit_rank(unit);
        if let Some((whole, fraction)) = number.split_once('.') {
            (
                rank,
                whole.parse::<u128>().expect("whole part") * 10
                    + fraction.parse::<u128>().expect("fraction"),
                true,
            )
        } else {
            (rank, number.parse::<u128>().expect("whole part"), false)
        }
    }

    fn unit_rank(unit: &str) -> usize {
        match unit {
            "B" => 0,
            "kB" => 1,
            "MB" => 2,
            "GB" => 3,
            "TB" => 4,
            "PB" => 5,
            "EB" => 6,
            _ => panic!("unknown unit {unit}"),
        }
    }

    fn reference_size(bytes: u64) -> (usize, u128, bool) {
        if bytes < 1_000 {
            return (0, u128::from(bytes), false);
        }

        let bytes = u128::from(bytes);
        let mut index = 0;
        while index + 1 < UNITS.len() && bytes >= UNITS[index + 1].1 {
            index += 1;
        }

        let factor = UNITS[index].1;
        let tenths = round_div(bytes * 10, factor);
        if tenths < 1_000 {
            return (index + 1, tenths, true);
        }

        let whole = round_div(bytes, factor);
        if whole >= 1_000
            && let Some((_, next_factor)) = UNITS.get(index + 1)
        {
            return (index + 2, round_div(bytes * 10, *next_factor), true);
        }

        (index + 1, whole, false)
    }

    #[test]
    fn size_is_monotone_in_bytes() {
        let samples = [0, 999, 1_000, 999_499, 999_950, 1_000_000, u64::MAX];
        for window in samples.windows(2) {
            let left = parse_size(&size(window[0]));
            let right = parse_size(&size(window[1]));
            assert!(left <= right, "{:?} > {:?}", left, right);
        }
    }

    #[test]
    fn date_text_round_trips_to_minutes() {
        let cases = [
            (0, 0),
            (1_702_742_700_000, 0),
            (1_702_742_700_000, 330),
            (1_702_742_700_000, -480),
        ];

        for (instant, offset) in cases {
            let text = date(instant, &FixedOffset::new(offset));
            let parsed = parse_date(&text);
            let local = instant + i64::from(offset) * 60_000;
            assert_eq!(
                parsed,
                (
                    local.div_euclid(DAY_MS as i64),
                    (local.rem_euclid(DAY_MS as i64) / 60_000) as u32
                ),
                "{text}"
            );
        }
    }

    fn parse_date(text: &str) -> (i64, u32) {
        let (date, time) = text.split_once(' ').expect("date and time");
        let mut date_parts = date.rsplitn(3, '-');
        let day = date_parts.next().expect("day").parse::<u32>().expect("day");
        let month = date_parts
            .next()
            .expect("month")
            .parse::<u32>()
            .expect("month");
        let year = date_parts
            .next()
            .expect("year")
            .parse::<i64>()
            .expect("year");
        let (hour, minute) = time.split_once(':').expect("hour and minute");
        let hour = hour.parse::<u32>().expect("hour");
        let minute = minute.parse::<u32>().expect("minute");

        (days_from_civil(year, month, day), hour * 60 + minute)
    }

    fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
        let year = if month <= 2 { year - 1 } else { year };
        let era = if year >= 0 { year } else { year - 399 } / 400;
        let year_of_era = year - era * 400;
        let month_prime = if month > 2 { month - 3 } else { month + 9 } as i64;
        let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

        era * 146_097 + day_of_era - 719_468
    }

    // Feature: view-frame, Property 10: Size formatter is faithful and ordered
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn size_is_parseable_and_monotone(a in any::<u64>(), b in any::<u64>()) {
            let (left_rank, left_value) = parse_size(&size(a));
            let (right_rank, right_value) = parse_size(&size(b));

            prop_assert!((0..=6).contains(&left_rank));
            prop_assert!((0..=6).contains(&right_rank));
            prop_assert!((left_rank, left_value) <= (right_rank, right_value) || b < a);
        }

        #[test]
        fn size_matches_the_reference(bytes in any::<u64>()) {
            let text = size(bytes);
            prop_assert_eq!(
                parse_size_exact(&text),
                reference_size(bytes),
                "{}",
                text
            );
        }
    }

    // Feature: view-frame, Property 11: Count formatter
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn counts_start_with_the_number(n in any::<u64>(), noun in any::<String>()) {
            let text = count(n, &noun);
            let number = text.split(' ').next().expect("a number");
            prop_assert_eq!(
                number.replace(',', "").parse::<u64>().ok(),
                Some(n)
            );
        }

        #[test]
        fn counts_use_the_right_form(n in any::<u64>(), noun in any::<String>()) {
            let trimmed = noun.trim();
            let expected = if trimmed.is_empty() {
                group_digits(n)
            } else if n == 1 {
                format!("{} {trimmed}", group_digits(n))
            } else {
                format!("{} {}", group_digits(n), plural(trimmed))
            };

            prop_assert_eq!(count(n, &noun), expected);
        }
    }

    // Feature: view-frame, Property 12: Date formatter round-trips the civil date
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn dates_round_trip(
            days in -719_528i64..=2_932_896,
            minute in 0u32..1_440,
            offset in -1_080i32..=1_080,
        ) {
            let local = days * DAY_MS as i64 + i64::from(minute) * 60_000;
            let instant = local - i64::from(offset) * 60_000;
            let text = date(instant, &FixedOffset::new(offset));

            prop_assert_eq!(
                parse_date(&text),
                (days, minute),
                "{}",
                text
            );
        }
    }

    // Feature: view-frame, Property 13: Relative formatter is monotone and total
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn relative_is_monotone(now in -1_000_000_000_000i64..=1_000_000_000_000, a in 45_000u64..1_000_000_000_000, b in 45_000u64..1_000_000_000_000) {
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            let low_parts = relative_parts(low);
            let high_parts = relative_parts(high);

            prop_assert!(low_parts.rank <= high_parts.rank);
            if low_parts.rank == high_parts.rank {
                prop_assert!(low_parts.count <= high_parts.count);
            }

            let past = relative(now.saturating_sub(low as i64), now);
            let future = relative(now.saturating_add(high as i64), now);
            prop_assert!(past.ends_with(" ago"), "{past}");
            prop_assert!(future.starts_with("in "), "{future}");
        }
    }

    #[test]
    fn numeric_formats_round_half_away_from_zero() {
        assert_eq!(number(1.25, 1).as_deref(), Some("1.3"));
        assert_eq!(number(-1.25, 1).as_deref(), Some("-1.3"));
        assert_eq!(number(-0.004, 2).as_deref(), Some("0"));
        assert_eq!(number(-0.0, 2).as_deref(), Some("0"));
        assert_eq!(
            money(1234.5, Currency::new("EUR")).as_deref(),
            Some("1,234.50 EUR")
        );
        assert_eq!(percent(0.125).as_deref(), Some("12.5%"));
    }

    #[test]
    fn parse_grouped_reads_every_format() {
        assert_eq!(parse_grouped("1,234.5"), Some(1234.5));
        assert_eq!(parse_grouped("1,234.50 EUR"), Some(1234.5));
        assert_eq!(parse_grouped("12.5%"), Some(12.5));
        assert_eq!(parse_grouped("10,000+"), Some(10000.0));
        assert_eq!(parse_grouped("-3"), Some(-3.0));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 13: Numeric formats round-trip through `parse_grouped`
        #[test]
        fn number_and_money_round_trip(value in -1e14f64..1e14, decimals in 0u8..=6) {
            let text = number(value, decimals).expect("inside the bound");
            let parsed = parse_grouped(&text).expect("the output parses");
            let tolerance = 0.5 * 10f64.powi(-i32::from(decimals)) + value.abs() * 1e-14 + 1e-9;
            prop_assert!((parsed - value).abs() <= tolerance, "{value} -> {text} -> {parsed}");

            let money_text = money(value, Some(Currency::new("USD").expect("code"))).expect("bound");
            let money_parsed = parse_grouped(&money_text).expect("the output parses");
            prop_assert!((money_parsed - value).abs() <= 0.005 + value.abs() * 1e-14 + 1e-9);
        }

        // Feature: plugin-mode, Property 13: Numeric formats round-trip through `parse_grouped`
        #[test]
        fn percent_round_trips(value in -1e12f64..1e12) {
            let text = percent(value).expect("inside the bound");
            let parsed = parse_grouped(&text).expect("the output parses");
            prop_assert!((parsed - value * 100.0).abs() <= 0.05 + value.abs() * 1e-12, "{value} -> {text}");
        }

        // Feature: plugin-mode, Property 13: Numeric formats round-trip through `parse_grouped`
        #[test]
        fn values_outside_the_bound_do_not_format(value in prop_oneof![1e15f64..1e300, -1e300f64..-1e15]) {
            prop_assert!(number(value, 2).is_none());
            prop_assert!(money(value, None).is_none());
        }
    }
}
