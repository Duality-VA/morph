//! UTC dates for the read tools.
//!
//! The model filters by `modified_after` / `modified_before` and reads the
//! modified time of every entry. Both directions use one calendar, proleptic
//! Gregorian in UTC, so a date it reads can be sent back unchanged.

const MS_PER_DAY: i64 = 86_400_000;

/// Days since 1970-01-01 of a civil date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Parses `YYYY-MM-DD`, optionally followed by `T` or a space and `HH:MM` or
/// `HH:MM:SS`, optionally ending in `Z`, as Unix milliseconds in UTC.
///
/// Returns `None` for anything else, including dates that do not exist.
pub fn parse(raw: &str) -> Option<i64> {
    let raw = raw.trim().trim_end_matches('Z');
    let (date, time) = match raw.split_once(['T', ' ']) {
        Some((date, time)) => (date, Some(time)),
        None => (raw, None),
    };
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=9999).contains(&year) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    // A date that does not exist (February 30th) does not survive the round trip.
    if civil_from_days(days) != (year, month, day) {
        return None;
    }
    let mut millis = days * MS_PER_DAY;
    if let Some(time) = time {
        let mut parts = time.split(':');
        let hour: i64 = parts.next()?.parse().ok()?;
        let minute: i64 = parts.next()?.parse().ok()?;
        let second: i64 = match parts.next() {
            Some(second) => second.parse().ok()?,
            None => 0,
        };
        if parts.next().is_some()
            || !(0..24).contains(&hour)
            || !(0..60).contains(&minute)
            || !(0..60).contains(&second)
        {
            return None;
        }
        millis += ((hour * 60 + minute) * 60 + second) * 1000;
    }
    Some(millis)
}

/// Formats Unix milliseconds as `YYYY-MM-DD HH:MM` in UTC.
pub fn format(millis: i64) -> String {
    let days = millis.div_euclid(MS_PER_DAY);
    let minutes = millis.rem_euclid(MS_PER_DAY) / 60_000;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip_through_the_calendar() {
        for text in ["1970-01-01", "2026-12-01", "2024-02-29", "1999-12-31"] {
            let millis = parse(text).expect("a real date");
            assert_eq!(format(millis), format!("{text} 00:00"));
        }
        let millis = parse("2026-12-01T04:46").expect("a date with a time");
        assert_eq!(format(millis), "2026-12-01 04:46");
        assert_eq!(parse("2026-12-01 04:46:30Z"), Some(millis + 30_000));
    }

    #[test]
    fn impossible_or_malformed_dates_are_refused() {
        for text in [
            "",
            "yesterday",
            "2026-02-30",
            "2026-13-01",
            "2026-12-01T25:00",
            "2026-12",
            "2026-12-01-02",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
