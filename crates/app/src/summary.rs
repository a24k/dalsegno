//! The opt-in daily summary of every stream, sent through the outbox like the others (D-25).
//!
//! The time of day is in the configured time zone, as notifications show it.

use crate::notify::SUMMARY;
use crate::zone::{date_at, moment_of};
use chrono::NaiveTime;
use chrono_tz::Tz;
use dalsegno_store::database::{Database, StoreError};
use dalsegno_store::streams::StreamState;
use serde_json::{Value, json};

const DAY_MS: i64 = 24 * 3_600_000;

/// The summary that is due at `now`, as its date and the time its failures are counted from.
/// One is due each day in `zone` once the time of day has passed, so moving the time later
/// does not send a second one that day.
fn due(at: NaiveTime, zone: Tz, last: Option<i64>, now: i64) -> Option<(String, i64)> {
    let today = date_at(now, zone)?;
    let scheduled = moment_of(today, at, zone)?;
    let is_sent_today = last.and_then(|ms| date_at(ms, zone)) == Some(today);
    let is_due = now >= scheduled && !is_sent_today;
    is_due.then(|| (today.to_string(), last.unwrap_or(now - DAY_MS)))
}

/// What a stream had on disk after the last sweep since it was registered, in bytes.
fn stored(database: &Database, stream_id: i64) -> Result<Option<u64>, StoreError> {
    let sample = database.stream_samples(stream_id, 1, 0)?.into_iter().next();
    Ok(sample.map(|sample| {
        sample
            .tracks
            .iter()
            .map(|track| track.held.bytes + track.unheld.bytes)
            .sum()
    }))
}

/// What every stream that has not ended looks like now, what the last sweep did, and the jobs
/// that failed since.
fn snapshot(database: &Database, since: i64) -> Result<Value, StoreError> {
    let streams: Vec<Value> = database
        .list_streams(u32::MAX, 0)?
        .into_iter()
        .filter(|stream| stream.state != StreamState::Ended)
        .map(|stream| {
            Ok(json!({
                "stream": stream.title,
                "state": stream.state.as_str(),
                "period": stream.period,
                "open": stream.open_fragments,
                "lost": stream.lost_fragments,
                "stored": stored(database, stream.id)?,
            }))
        })
        .collect::<Result<_, StoreError>>()?;
    let sweep = database.latest_sweep()?.map(|sweep| {
        json!({
            "at": sweep.at,
            "fragments": sweep.removed.fragments,
            "bytes": sweep.removed.bytes,
            "free": sweep.free,
        })
    });
    let failed: Vec<Value> = database
        .failed_jobs_since(since)?
        .into_iter()
        .map(|(kind, count)| json!({ "kind": kind, "count": count }))
        .collect();
    Ok(json!({ "since": since, "streams": streams, "sweep": sweep, "failed": failed }))
}

/// Queues the summary if one is due at `at` each day in `zone`, and returns whether it did.
pub fn enqueue_summary_if_due(
    database: &Database,
    at: NaiveTime,
    zone: Tz,
    now: i64,
) -> Result<bool, StoreError> {
    let Some((date, since)) = due(at, zone, database.last_notification_at(SUMMARY)?, now) else {
        return Ok(false);
    };
    let body = snapshot(database, since)?;
    let subject = format!("summary:{date}");
    database.enqueue_notification(SUMMARY, &subject, &body.to_string(), now)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use chrono_tz::America::New_York;
    use chrono_tz::Asia::Tokyo;
    use dalsegno_store::jobs::{JobClass, NewJob};
    use dalsegno_store::samples::{SweepRecord, TrackSample};
    use dalsegno_store::streams::NewStream;
    use dalsegno_store::usage::Amount;

    /// 11/04 09:00 in Japan.
    const NINE: i64 = 1_793_750_400_000;
    const MINUTE_MS: i64 = 60_000;

    fn nine() -> NaiveTime {
        NaiveTime::from_hms_opt(9, 0, 0).unwrap()
    }

    fn summaries(database: &Database) -> Vec<(String, Value)> {
        database
            .pending_notifications(100)
            .unwrap()
            .into_iter()
            .filter(|notice| notice.kind == SUMMARY)
            .map(|notice| (notice.subject, serde_json::from_str(&notice.body).unwrap()))
            .collect()
    }

    fn with_stream(state: StreamState) -> Database {
        let database = Database::open_in_memory().unwrap();
        let id = database
            .insert_stream(&NewStream {
                video_id: "abcDEF123_-".to_string(),
                title: "Example TV".to_string(),
                channel_id: None,
                channel_name: None,
                thumbnail_url: None,
                video_itag: None,
                audio_itag: 140,
                fragment_len: 5.0,
                registered_at: 0,
            })
            .unwrap();
        database.set_stream_state(id, state, None).unwrap();
        database
    }

    #[test]
    fn the_test_time_is_nine_in_japan() {
        let at = DateTime::parse_from_rfc3339("2026-11-04T09:00:00+09:00").unwrap();

        assert_eq!(at.timestamp_millis(), NINE);
    }

    #[test]
    fn nothing_is_due_before_the_time() {
        assert_eq!(due(nine(), Tokyo, None, NINE - MINUTE_MS), None);
    }

    #[test]
    fn the_first_summary_counts_the_last_day() {
        assert_eq!(
            due(nine(), Tokyo, None, NINE),
            Some(("2026-11-04".to_string(), NINE - DAY_MS))
        );
    }

    #[test]
    fn a_summary_is_sent_once_a_day() {
        let sent = NINE + MINUTE_MS;

        assert_eq!(due(nine(), Tokyo, Some(sent), NINE + 2 * MINUTE_MS), None);
        assert_eq!(
            due(nine(), Tokyo, Some(sent), NINE + DAY_MS),
            Some(("2026-11-05".to_string(), sent))
        );
    }

    #[test]
    fn the_day_and_the_time_are_those_of_the_zone() {
        // Nine in Japan on 11/04 is 19:00 on 11/03 in New York.
        let seven = NaiveTime::from_hms_opt(19, 0, 0).unwrap();

        assert_eq!(due(seven, New_York, None, NINE - MINUTE_MS), None);
        assert_eq!(
            due(seven, New_York, None, NINE),
            Some(("2026-11-03".to_string(), NINE - DAY_MS))
        );
    }

    #[test]
    fn a_later_time_on_the_same_day_sends_nothing_more() {
        let sent = NINE + MINUTE_MS;
        let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();

        assert_eq!(
            due(noon, Tokyo, Some(sent), NINE + 3 * 60 * MINUTE_MS),
            None
        );
    }

    #[test]
    fn a_late_start_still_sends_that_day() {
        let yesterday = NINE - DAY_MS;

        assert_eq!(
            due(nine(), Tokyo, Some(yesterday), NINE + 5 * 60 * MINUTE_MS),
            Some(("2026-11-04".to_string(), yesterday))
        );
    }

    #[test]
    fn the_summary_holds_each_stream_and_the_failures_since() {
        let mut database = with_stream(StreamState::Recording);
        let amount = |fragments| Amount {
            fragments,
            bytes: fragments * 100,
        };
        let sweep = SweepRecord {
            at: NINE - 1,
            removed: amount(2),
            free: None,
        };
        let track = TrackSample {
            itag: 140,
            held: amount(4),
            version_only: amount(3),
            unheld: amount(1),
        };
        database.record_sweep(&sweep, &[(1, track)]).unwrap();
        let job = NewJob {
            kind: "backfill".to_string(),
            class: JobClass::Cpu,
            target: "{}".to_string(),
        };
        database.enqueue_job(&job, 0).unwrap();
        let claimed = database.claim_job(JobClass::Cpu, 0).unwrap().unwrap();
        database
            .finish_job(claimed.id, Err("offline"), NINE - MINUTE_MS)
            .unwrap();

        assert!(enqueue_summary_if_due(&database, nine(), Tokyo, NINE).unwrap());

        let (subject, body) = &summaries(&database)[0];
        assert_eq!(subject, "summary:2026-11-04");
        assert_eq!(
            body["streams"],
            json!([{
                "stream": "Example TV",
                "state": "recording",
                "period": null,
                "open": 0,
                "lost": 0,
                "stored": 500,
            }])
        );
        assert_eq!(body["failed"], json!([{ "kind": "backfill", "count": 1 }]));
        assert_eq!(
            body["sweep"],
            json!({ "at": NINE - 1, "fragments": 2, "bytes": 200, "free": null })
        );
        assert_eq!(body["since"], NINE - DAY_MS);
    }

    #[test]
    fn an_ended_stream_is_left_out_and_a_second_look_sends_nothing() {
        let database = with_stream(StreamState::Ended);

        assert!(enqueue_summary_if_due(&database, nine(), Tokyo, NINE).unwrap());
        assert!(!enqueue_summary_if_due(&database, nine(), Tokyo, NINE + MINUTE_MS).unwrap());

        let sent = summaries(&database);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1["streams"], json!([]));
    }
}
