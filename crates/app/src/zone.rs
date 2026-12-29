//! The time zone that every wall-clock time is shown in. Stored times stay UTC.

use chrono::{DateTime, LocalResult, NaiveDate, NaiveTime, Offset, TimeZone};
use chrono_tz::Tz;
use dalsegno_core::export::LocalTime;

/// The zone when nothing sets one.
pub const DEFAULT_ZONE: Tz = Tz::UTC;
/// How a time is shown: month, day, time, and the zone's abbreviation or offset.
const TIME_FORMAT: &str = "%m/%d %H:%M %Z";
const DAY_SECONDS: i64 = 86_400;

/// Reads an IANA name such as `Asia/Tokyo`. The colon that `TZ` may start with is dropped.
pub fn parse_zone(text: &str) -> Option<Tz> {
    let name = text.trim();
    name.strip_prefix(':').unwrap_or(name).parse().ok()
}

/// A moment as the operator reads it, such as `11/04 22:00 JST`.
pub fn shown(ms: i64, zone: Tz) -> Option<String> {
    DateTime::from_timestamp_millis(ms)
        .map(|at| at.with_timezone(&zone).format(TIME_FORMAT).to_string())
}

/// A moment in the zone of that name, or in UTC when the name is not known here.
pub fn shown_in(ms: i64, zone: &str) -> String {
    shown(ms, parse_zone(zone).unwrap_or(DEFAULT_ZONE)).unwrap_or_default()
}

/// The date in `zone` at a moment.
pub(crate) fn date_at(ms: i64, zone: Tz) -> Option<NaiveDate> {
    Some(
        DateTime::from_timestamp_millis(ms)?
            .with_timezone(&zone)
            .date_naive(),
    )
}

/// When the clocks of `zone` show `at` on `date`, in epoch milliseconds: the first time when
/// they show it twice, and as long after the change when a change of clocks skips it.
pub(crate) fn moment_of(date: NaiveDate, at: NaiveTime, zone: Tz) -> Option<i64> {
    let local = date.and_time(at);
    match zone.from_local_datetime(&local) {
        LocalResult::Single(moment) | LocalResult::Ambiguous(moment, _) => {
            Some(moment.timestamp_millis())
        }
        LocalResult::None => {
            let day_before = local.and_utc().timestamp() - DAY_SECONDS;
            let offset = offset_seconds(day_before, zone)?;
            Some((local.and_utc().timestamp() - i64::from(offset)) * 1000)
        }
    }
}

fn offset_seconds(seconds: i64, zone: Tz) -> Option<i32> {
    let moment = DateTime::from_timestamp(seconds, 0)?.with_timezone(&zone);
    Some(moment.offset().fix().local_minus_utc())
}

/// The wall clock of `zone` at a moment in Unix seconds, from which names are built.
pub(crate) fn local_time(seconds: i64, zone: Tz) -> LocalTime {
    LocalTime::from_unix(seconds, offset_seconds(seconds, zone).unwrap_or(0))
}

/// The abbreviation of `zone` at a moment in Unix seconds, or its offset when it has none.
pub(crate) fn abbreviation(seconds: i64, zone: Tz) -> String {
    DateTime::from_timestamp(seconds, 0).map_or_else(String::new, |at| {
        at.with_timezone(&zone).format("%Z").to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::America::{New_York, Sao_Paulo};
    use chrono_tz::Asia::Tokyo;

    /// 2026-11-04 13:00 UTC.
    const MOMENT_MS: i64 = 1_793_797_200_000;

    fn at(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }

    fn utc_of(date: (i32, u32, u32), time: NaiveTime, zone: Tz) -> String {
        let date = NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap();
        let ms = moment_of(date, time, zone).unwrap();
        DateTime::from_timestamp_millis(ms)
            .unwrap()
            .format("%H:%M")
            .to_string()
    }

    #[test]
    fn a_zone_is_read_by_its_iana_name() {
        assert_eq!(parse_zone("Asia/Tokyo"), Some(Tokyo));
        assert_eq!(parse_zone(" :Asia/Tokyo "), Some(Tokyo));
        assert_eq!(parse_zone("UTC"), Some(DEFAULT_ZONE));
        assert_eq!(parse_zone("JST-9"), None);
        assert_eq!(parse_zone("Mars/Olympus"), None);
        assert_eq!(parse_zone(""), None);
    }

    #[test]
    fn a_moment_carries_the_abbreviation_or_the_offset() {
        let shown = |zone| shown(MOMENT_MS, zone).unwrap();

        assert_eq!(shown(Tokyo), "11/04 22:00 JST");
        assert_eq!(shown(DEFAULT_ZONE), "11/04 13:00 UTC");
        assert_eq!(shown(New_York), "11/04 08:00 EST");
        assert_eq!(shown(Sao_Paulo), "11/04 10:00 -03");
        assert_eq!(shown_in(MOMENT_MS, "Asia/Tokyo"), "11/04 22:00 JST");
        assert_eq!(shown_in(MOMENT_MS, "Mars/Olympus"), "11/04 13:00 UTC");
        assert_eq!(abbreviation(MOMENT_MS / 1000, Tokyo), "JST");
    }

    #[test]
    fn names_follow_summer_time() {
        // 2026-07-01 12:00 UTC and 2026-11-04 13:00 UTC.
        assert_eq!(
            local_time(1_782_907_200, New_York).iso_minute(),
            "2026-07-01 08:00"
        );
        assert_eq!(
            local_time(MOMENT_MS / 1000, New_York).iso_minute(),
            "2026-11-04 08:00"
        );
    }

    #[test]
    fn a_time_that_a_change_of_clocks_skips_or_repeats_still_comes_once() {
        // Clocks went from 02:00 to 03:00 on 2026-03-08, and from 02:00 to 01:00 on 2026-11-01.
        assert_eq!(utc_of((2026, 3, 8), at(2, 30), New_York), "07:30");
        assert_eq!(utc_of((2026, 11, 1), at(1, 30), New_York), "05:30");
        assert_eq!(utc_of((2026, 11, 4), at(9, 0), Tokyo), "00:00");
    }
}
