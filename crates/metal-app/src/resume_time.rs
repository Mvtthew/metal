//! The resume time of a paused account, as shown in the status bar: a countdown and the exact
//! time for the tooltip. Pure functions (no GUI, no clock) so they can be unit tested.

/// An ISO 8601 time with a UTC offset, e.g. `2026-12-07T16:20:00.000+01:00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsoTime {
    /// Seconds since 1970-01-01T00:00:00Z.
    pub epoch: i64,
    /// Offset from UTC in seconds (`+01:00` is 3600).
    pub offset: i32,
    /// The wall-clock fields exactly as written in the string.
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The inverse of `days_from_civil`: (year, month, day).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

fn digits(s: &str, from: usize, len: usize) -> Option<u32> {
    let part = s.get(from..from + len)?;
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// Parses `YYYY-MM-DDTHH:MM[:SS[.fraction]]` followed by `Z`, `+HH:MM`, `-HH:MM` (or `±HHMM`).
/// A time without an offset is rejected, as it would be ambiguous.
pub fn parse_iso(s: &str) -> Option<IsoTime> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 17 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' {
        return None;
    }
    let year = digits(s, 0, 4)? as i64;
    let (month, day) = (digits(s, 5, 2)?, digits(s, 8, 2)?);
    let (hour, minute) = (digits(s, 11, 2)?, digits(s, 14, 2)?);
    let mut pos = 16;
    let mut second = 0;
    if b.get(pos) == Some(&b':') {
        second = digits(s, pos + 1, 2)?;
        pos += 3;
        if b.get(pos) == Some(&b'.') {
            let frac = s[pos + 1..].bytes().take_while(u8::is_ascii_digit).count();
            if frac == 0 {
                return None;
            }
            pos += 1 + frac;
        }
    }
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let offset = match &s[pos..] {
        "Z" | "z" => 0,
        rest => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (h, m) = match rest.len() {
                6 if rest.as_bytes()[3] == b':' => (digits(rest, 1, 2)?, digits(rest, 4, 2)?),
                5 => (digits(rest, 1, 2)?, digits(rest, 3, 2)?),
                _ => return None,
            };
            if h > 23 || m > 59 {
                return None;
            }
            sign * (h * 3600 + m * 60) as i32
        }
    };
    let local = days_from_civil(year, month, day) * 86_400 + (hour * 3600 + minute * 60 + second) as i64;
    Some(IsoTime { epoch: local - offset as i64, offset, year, month, day, hour, minute })
}

/// "resumes in ..." wording for the time left between `now` and `target` (epoch seconds).
pub fn countdown_text(now: i64, target: i64) -> String {
    let left = target - now;
    if left <= 0 {
        return "resuming…".into();
    }
    if left < 60 {
        return "resumes in under a minute".into();
    }
    if left > 48 * 3600 {
        let days = left / 86_400;
        return format!("resumes in {days} days");
    }
    let minutes = (left + 59) / 60;
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("resumes in {m} min"),
        (h, 0) => format!("resumes in {h} h"),
        (h, m) => format!("resumes in {h} h {m} min"),
    }
}

/// Tooltip with the exact time: `Resumes at 16:20` today, else `Resumes on 2026-12-10 at 16:20`.
/// "Today" is the current UTC time shifted by the offset of the string.
pub fn tooltip_text(now: i64, at: &IsoTime) -> String {
    let today = civil_from_days((now + at.offset as i64).div_euclid(86_400));
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    if today == (at.year, at.month, at.day) {
        format!("Resumes at {time}")
    } else {
        format!("Resumes on {:04}-{:02}-{:02} at {time}", at.year, at.month, at.day)
    }
}

/// The `HH:MM` clock part of a local ISO time as the sidecar writes it.
pub fn clock(time: &str) -> String {
    time.chars().skip(11).take(5).collect()
}

/// True when `at` falls on the same calendar day as `now`, read in the offset of `at`.
pub fn is_today(now: i64, at: &IsoTime) -> bool {
    civil_from_days((now + at.offset as i64).div_euclid(86_400)) == (at.year, at.month, at.day)
}

/// The calendar year of `now` read in the given UTC offset (seconds).
pub fn year_at(now: i64, offset: i32) -> i64 {
    civil_from_days((now + offset as i64).div_euclid(86_400)).0
}

/// Three-letter weekday of the calendar date of `at`.
pub fn weekday_name(at: &IsoTime) -> &'static str {
    // 1970-01-01 was a Thursday.
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    NAMES[(days_from_civil(at.year, at.month, at.day) + 3).rem_euclid(7) as usize]
}

/// Countdown and tooltip for a `resumes_at` string, or `None` when it cannot be parsed.
pub fn describe(resumes_at: &str, now: i64) -> Option<(String, String)> {
    let at = parse_iso(resumes_at)?;
    Some((countdown_text(now, at.epoch), tooltip_text(now, &at)))
}

/// A calendar date: year, month, day.
pub type Date = (i64, u32, u32);

/// The calendar date of an epoch read in a UTC offset (seconds).
pub fn local_date(epoch: i64, offset: i32) -> Date {
    civil_from_days((epoch + offset as i64).div_euclid(86_400))
}

/// The date `days` after `date` (negative: before).
pub fn add_days(date: Date, days: i64) -> Date {
    civil_from_days(days_from_civil(date.0, date.1, date.2) + days)
}

/// Days from `from` to `to` (negative when `to` is earlier).
pub fn days_between(from: Date, to: Date) -> i64 {
    days_from_civil(to.0, to.1, to.2) - days_from_civil(from.0, from.1, from.2)
}

/// `YYYY-MM-DD`.
pub fn date_string(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.0, date.1, date.2)
}

/// Parses `YYYY-MM-DD`.
pub fn parse_date(text: &str) -> Option<Date> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d) = (digits(text, 0, 4)? as i64, digits(text, 5, 2)?, digits(text, 8, 2)?);
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then_some((y, m, d))
}

/// Three-letter weekday of a date.
pub fn date_weekday(date: Date) -> &'static str {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    NAMES[(days_from_civil(date.0, date.1, date.2) + 3).rem_euclid(7) as usize]
}

/// The current time in epoch seconds.
pub fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-07T15:20:00Z, the instant used throughout.
    const NOON: i64 = 1_796_656_800;

    #[test]
    fn parses_offsets_and_fractions() {
        let utc = parse_iso("2026-12-07T15:20:00Z").unwrap();
        assert_eq!(utc.epoch, NOON);
        assert_eq!(utc.offset, 0);
        let plus = parse_iso("2026-12-07T16:20:00.000+01:00").unwrap();
        assert_eq!((plus.epoch, plus.offset, plus.hour, plus.minute), (NOON, 3600, 16, 20));
        let minus = parse_iso("2026-12-07T10:20:00-05:00").unwrap();
        assert_eq!((minus.epoch, minus.offset), (NOON, -18_000));
        assert_eq!(parse_iso("2026-12-07T16:20:00.5+0100").unwrap().epoch, NOON);
        assert_eq!(parse_iso("2026-12-07T16:20+01:00").unwrap().epoch, NOON);
        assert_eq!(parse_iso("1970-01-01T00:00:00Z").unwrap().epoch, 0);
        assert_eq!(parse_iso("2024-02-29T00:00:00Z").unwrap().epoch, 1_709_164_800);
    }

    #[test]
    fn rejects_garbage() {
        for s in ["", "soon", "2026-12-07", "2026-12-07T16:20:00", "2026-13-07T16:20:00Z", "2026-02-30T16:20:00Z", "2026-12-07T25:20:00Z", "2026-12-07T16:20:00+1:00", "2026-12-07T16:20:00.Z", "2026-12-07T16:20:00 Z"] {
            assert_eq!(parse_iso(s), None, "{s}");
        }
    }

    #[test]
    fn civil_round_trip() {
        for d in [-1000, -1, 0, 1, 59, 60, 10_000, 20_000, 30_000] {
            let (y, m, day) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, day), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn countdown_wording() {
        let now = 1_000_000;
        let c = |secs: i64| countdown_text(now, now + secs);
        assert_eq!(c(-5), "resuming…");
        assert_eq!(c(0), "resuming…");
        assert_eq!(c(1), "resumes in under a minute");
        assert_eq!(c(59), "resumes in under a minute");
        assert_eq!(c(60), "resumes in 1 min");
        assert_eq!(c(61), "resumes in 2 min");
        assert_eq!(c(15 * 60), "resumes in 15 min");
        assert_eq!(c(59 * 60 + 1), "resumes in 1 h");
        assert_eq!(c(3600), "resumes in 1 h");
        assert_eq!(c(3601), "resumes in 1 h 1 min");
        assert_eq!(c(2 * 3600 + 15 * 60), "resumes in 2 h 15 min");
        assert_eq!(c(48 * 3600), "resumes in 48 h");
        assert_eq!(c(48 * 3600 + 1), "resumes in 2 days");
        assert_eq!(c(3 * 86_400 + 80_000), "resumes in 3 days");
    }

    #[test]
    fn tooltip_today_and_other_day() {
        let at = parse_iso("2026-12-07T16:20:00.000+01:00").unwrap();
        // 2026-12-07T10:00:00Z is 11:00 on the 7th at +01:00.
        assert_eq!(tooltip_text(NOON - 5 * 3600 - 20 * 60, &at), "Resumes at 16:20");
        // 2026-12-07T23:30:00Z is already 00:30 on the 8th at +01:00.
        assert_eq!(tooltip_text(NOON + 8 * 3600 + 10 * 60, &at), "Resumes on 2026-12-07 at 16:20");
        let later = parse_iso("2026-12-10T16:20:00+01:00").unwrap();
        assert_eq!(tooltip_text(NOON, &later), "Resumes on 2026-12-10 at 16:20");
    }

    #[test]
    fn clock_weekday_and_today() {
        assert_eq!(clock("2026-12-07T16:20:00.000+01:00"), "16:20");
        let at = parse_iso("2026-12-07T16:20:00.000+01:00").unwrap();
        assert_eq!(weekday_name(&at), "Mon");
        assert_eq!(weekday_name(&parse_iso("1970-01-01T00:00:00Z").unwrap()), "Thu");
        assert_eq!(weekday_name(&parse_iso("2026-12-10T08:00:00Z").unwrap()), "Thu");
        assert!(is_today(NOON, &at));
        assert!(!is_today(NOON + 8 * 3600 + 10 * 60, &at));
    }

    #[test]
    fn describe_combines_both() {
        let (count, tip) = describe("2026-12-07T16:20:00.000+01:00", NOON - 2 * 3600 - 15 * 60).unwrap();
        assert_eq!(count, "resumes in 2 h 15 min");
        assert_eq!(tip, "Resumes at 16:20");
        assert_eq!(describe("nonsense", NOON), None);
    }
}
