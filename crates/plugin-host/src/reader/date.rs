//! Date conversion shared by `doc.parse_date`, the spreadsheet reader and the
//! PDF metadata reader.

/// Milliseconds in one day.
const DAY_MS: i64 = 86_400_000;

/// Parses the four documented date forms to epoch milliseconds.
///
/// The forms are `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]` with an optional `Z`,
/// `DD.MM.YYYY` and `MM/DD/YYYY`. Every reading is UTC.
pub fn parse_date(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.len() >= 10
        && text.as_bytes().get(4) == Some(&b'-')
        && text.as_bytes().get(7) == Some(&b'-')
    {
        return parse_iso(text);
    }
    if text.len() == 10
        && text.as_bytes().get(2) == Some(&b'.')
        && text.as_bytes().get(5) == Some(&b'.')
    {
        let day = number(&text[0..2])?;
        let month = number(&text[3..5])?;
        let year = number(&text[6..10])?;
        return date_ms(year, month, day, 0, 0, 0);
    }
    if text.len() == 10
        && text.as_bytes().get(2) == Some(&b'/')
        && text.as_bytes().get(5) == Some(&b'/')
    {
        let month = number(&text[0..2])?;
        let day = number(&text[3..5])?;
        let year = number(&text[6..10])?;
        return date_ms(year, month, day, 0, 0, 0);
    }
    None
}

fn parse_iso(text: &str) -> Option<i64> {
    let year = number(&text[0..4])?;
    let month = number(&text[5..7])?;
    let day = number(&text[8..10])?;
    if text.len() == 10 {
        return date_ms(year, month, day, 0, 0, 0);
    }
    if text.as_bytes().get(10) != Some(&b'T') && text.as_bytes().get(10) != Some(&b' ') {
        return None;
    }
    let rest = text[11..].strip_suffix('Z').unwrap_or(&text[11..]);
    if rest.contains('+') || rest.contains('-') {
        return None;
    }
    let mut parts = rest.split(':');
    let hour = number(parts.next()?)?;
    let minute = number(parts.next()?)?;
    let second = match parts.next() {
        Some(second) => number(second)?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    date_ms(year, month, day, hour, minute, second)
}

fn number(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn date_ms(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option<i64> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if day > days_in_month(year, month) {
        return None;
    }
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * DAY_MS + hour * 3_600_000 + minute * 60_000 + second * 1_000)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days from the Unix epoch to a civil date (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month_prime = (month + 9) % 12;
    let doy = (153 * month_prime + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a Unix day number.
pub(crate) fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// The epoch base of the 1900 date system: serial 0 is 1899-12-30.
///
/// Exercised by the unit tests; the calamine reader uses its own equivalent.
#[allow(dead_code)]
fn base_1900() -> i64 {
    days_from_civil(1899, 12, 30)
}

/// Converts an Excel serial date to epoch milliseconds.
///
/// Exercised by the unit tests; the calamine reader uses its own equivalent.
#[allow(dead_code)]
pub(crate) fn excel_serial_ms(serial: f64, date1904: bool) -> Option<i64> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    let mut whole = serial.trunc() as i64;
    let fraction = serial - serial.trunc();
    if date1904 {
        whole += 1_462;
    } else if (1..=59).contains(&whole) {
        // The 1900 leap-year bug: serial 60 is the day that never existed.
        whole += 1;
    }
    let mut seconds = (fraction * 86_400.0).round() as i64;
    if seconds >= 86_400 {
        seconds -= 86_400;
        whole += 1;
    }
    Some((base_1900() + whole) * DAY_MS + seconds * 1_000)
}

/// Formats an Excel serial date as `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS`.
#[allow(dead_code)]
pub(crate) fn excel_serial_text(serial: f64, date1904: bool) -> Option<String> {
    let ms = excel_serial_ms(serial, date1904)?;
    Some(format_ms(ms))
}

/// Formats epoch milliseconds as `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS`.
pub(crate) fn format_ms(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let rest = ms.rem_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    if rest == 0 {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        let seconds = rest / 1_000;
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
            seconds / 3_600,
            (seconds / 60) % 60,
            seconds % 60
        )
    }
}

/// Parses a PDF date string (`D:YYYYMMDDHHmmSSOHH'mm'`) to epoch milliseconds.
pub(crate) fn pdf_date(text: &str) -> Option<i64> {
    let text = text.trim();
    let body = text.strip_prefix("D:").unwrap_or(text);
    if body.len() < 4 {
        return None;
    }
    let year = number(body.get(0..4)?)?;
    let month = number(body.get(4..6).unwrap_or("01")).unwrap_or(1);
    let day = number(body.get(6..8).unwrap_or("01")).unwrap_or(1);
    let hour = number(body.get(8..10).unwrap_or("00")).unwrap_or(0);
    let minute = number(body.get(10..12).unwrap_or("00")).unwrap_or(0);
    let second = number(body.get(12..14).unwrap_or("00")).unwrap_or(0);
    let mut ms = date_ms(year, month, day, hour, minute, second)?;
    let rest = &body[14.min(body.len())..];
    if rest.starts_with('+') || rest.starts_with('-') {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let offset = &rest[1..];
        let parts: Vec<&str> = offset.split('\'').collect();
        let hours = number(parts.first().copied().unwrap_or("0"))?;
        let minutes = parts.get(1).and_then(|part| number(part)).unwrap_or(0);
        ms -= sign * (hours * 3_600_000 + minutes * 60_000);
    }
    Some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_documented_forms_parse_as_utc() {
        let expected = Some(days_from_civil(2026, 12, 15) * DAY_MS);
        assert_eq!(parse_date("2026-12-15"), expected);
        assert_eq!(parse_date("15.12.2026"), expected);
        assert_eq!(parse_date("12/15/2026"), expected);
        assert_eq!(parse_date(" 2026-12-15 "), expected);
        assert_eq!(
            parse_date("2026-12-15T09:30:00Z"),
            Some(days_from_civil(2026, 12, 15) * DAY_MS + 9 * 3_600_000 + 30 * 60_000)
        );
        assert_eq!(
            parse_date("2026-12-15T09:30"),
            parse_date("2026-12-15T09:30:00")
        );
    }

    #[test]
    fn impossible_dates_and_other_zones_are_rejected() {
        assert_eq!(parse_date("2026-02-30"), None);
        assert_eq!(parse_date("2026-13-01"), None);
        assert_eq!(parse_date("2026-12-15T09:30:00+01:00"), None);
        assert_eq!(parse_date("2026/12/15"), None);
        assert_eq!(parse_date("tomorrow"), None);
    }

    #[test]
    fn the_1900_system_has_the_leap_year_shift() {
        let serial = |value: f64| excel_serial_text(value, false).expect("a date");
        assert_eq!(serial(1.0), "1900-01-01");
        assert_eq!(serial(59.0), "1900-02-28");
        assert_eq!(serial(60.0), "1900-02-28");
        assert_eq!(serial(61.0), "1900-03-01");
        assert_eq!(serial(45_000.0), "2023-03-15");
        assert_eq!(serial(45_000.5), "2023-03-15T12:00:00");
    }

    #[test]
    fn the_1904_system_is_shifted_by_1462_days() {
        assert_eq!(excel_serial_text(0.0, true).expect("a date"), "1904-01-01");
        assert_eq!(excel_serial_text(0.0, false).expect("a date"), "1899-12-30");
    }

    #[test]
    fn pdf_dates_are_utc_and_accept_an_offset() {
        let days = days_from_civil(2026, 12, 15);
        assert_eq!(
            pdf_date("D:20261215093000Z"),
            Some(days * DAY_MS + 9 * 3_600_000 + 30 * 60_000)
        );
        assert_eq!(
            pdf_date("D:20261215093000+01'00'"),
            Some(days * DAY_MS + 8 * 3_600_000 + 30 * 60_000)
        );
        assert_eq!(pdf_date("D:20261215"), Some(days * DAY_MS));
    }

    #[test]
    fn civil_dates_round_trip() {
        for days in -20_000..20_000 {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days);
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(128))]

        /// Property 23: `parse_date` reads exactly the four forms.
        #[test]
        fn parse_date_reads_exactly_the_four_forms(
            year in 1_i64..10_000,
            month in 1_i64..13,
            day in 1_i64..32,
        ) {
            let valid = day <= days_in_month(year, month);
            let iso = format!("{year:04}-{month:02}-{day:02}");
            let dotted = format!("{day:02}.{month:02}.{year:04}");
            let slashed = format!("{month:02}/{day:02}/{year:04}");
            if valid {
                let expected = days_from_civil(year, month, day) * DAY_MS;
                proptest::prop_assert_eq!(parse_date(&iso), Some(expected));
                proptest::prop_assert_eq!(parse_date(&dotted), Some(expected));
                proptest::prop_assert_eq!(parse_date(&slashed), Some(expected));
            } else {
                proptest::prop_assert_eq!(parse_date(&iso), None);
                proptest::prop_assert_eq!(parse_date(&dotted), None);
            }
        }
    }
}
