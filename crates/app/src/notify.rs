//! The words of a notification. UI text and notifications are English (D-28).

use crate::storage::size_text;
use crate::zone::shown;
use chrono_tz::Tz;
use dalsegno_io::webhook::{Link, Message, Tone};
use dalsegno_store::notifications::Notification;
use serde_json::Value;

/// The kind of a notification about a change.
pub const CHANGE: &str = "change";
/// The kind of a notification about a DVR deadline.
pub const DEADLINE: &str = "deadline";
/// The kind of a notification about a stream.
pub const STREAM: &str = "stream";
/// The kind of a notification about a hole that cannot be filled.
pub const GAP: &str = "gap";
/// The kind of a notification about the service itself.
pub const SERVICE: &str = "service";
/// The kind of the daily summary.
pub const SUMMARY: &str = "summary";
/// The kind of a notification about an export that has finished or failed.
pub const EXPORT: &str = "export";
/// The kind of a notification about a sweep that failed.
pub const SWEEP: &str = "sweep";

const HOUR_MS: f64 = 3_600_000.0;

fn number(body: &Value, key: &str) -> f64 {
    body[key].as_f64().unwrap_or(0.0)
}

fn text<'a>(body: &'a Value, key: &str) -> &'a str {
    body[key].as_str().unwrap_or("unknown")
}

/// Counts a noun, so that one job is not "1 jobs".
fn count(amount: f64, noun: &str) -> String {
    let suffix = if amount == 1.0 { "" } else { "s" };
    format!("{amount:.0} {noun}{suffix}")
}

fn capitalised(words: &str) -> String {
    let mut characters = words.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

fn time_left(deadline_ms: f64, now: i64) -> String {
    let hours = (deadline_ms - now as f64) / HOUR_MS;
    if hours <= 0.0 {
        "no time left".to_string()
    } else if hours < 1.0 {
        "under an hour left".to_string()
    } else {
        format!("{} left", count(hours.round(), "hour"))
    }
}

/// When the old version must be exported by, as date, time and hours left.
fn by_deadline(body: &Value, zone: Tz, now: i64) -> String {
    let deadline_ms = body["dvr_deadline_at"].as_f64();
    let when = deadline_ms.and_then(|ms| shown(ms as i64, zone));
    match (deadline_ms, when) {
        (Some(ms), Some(when)) => format!(" by {when} ({})", time_left(ms, now)),
        _ => String::new(),
    }
}

fn change_id(subject: &str) -> Option<&str> {
    subject.strip_prefix("change:")?.split(':').next()
}

fn clip_id(subject: &str) -> Option<&str> {
    subject.strip_prefix("clip:")?.split(':').next()
}

fn link(notification: &Notification, public_url: Option<&str>) -> Option<Link> {
    let base = public_url?.trim_end_matches('/');
    let subject = notification.subject.as_str();
    let (label, path) = if let Some(id) = change_id(subject) {
        (format!("Open change {id}"), format!("changes/{id}"))
    } else if let Some(id) = clip_id(subject) {
        (format!("Open clip {id}"), format!("clips/{id}/export"))
    } else if matches!(notification.kind.as_str(), SERVICE | SWEEP) {
        ("Open the jobs".to_string(), "jobs".to_string())
    } else if notification.kind == SUMMARY {
        ("Open the dashboard".to_string(), String::new())
    } else {
        ("Open the streams".to_string(), "streams".to_string())
    };
    Some(Link {
        label,
        url: format!("{base}/{path}"),
    })
}

/// "Change 7", so a post says which change without its link.
fn change_name(subject: &str) -> String {
    change_id(subject).map_or_else(|| "Change".to_string(), |id| format!("Change {id}"))
}

fn describe_change(
    notification: &Notification,
    body: &Value,
    zone: Tz,
    now: i64,
) -> (String, String, Tone) {
    let change = change_name(&notification.subject);
    if notification.subject.ends_with(":dismissed") {
        return (
            format!("{change} dismissed"),
            "A whole cycle matched the old version, so there is nothing to export.".to_string(),
            Tone::Good,
        );
    }
    if notification.subject.ends_with(":confirmed") {
        return (
            format!("{change} confirmed"),
            format!(
                "The period went from {:.1} s to {:.1} s, with {} compared.",
                number(body, "old_period"),
                number(body, "new_period"),
                count(number(body, "regions"), "region"),
            ),
            Tone::Notice,
        );
    }
    // The first signal can be audio that matches nothing, which has no length yet.
    let so_far = body["delta"].as_f64().map_or_else(
        || "Its length is not measured yet.".to_string(),
        |delta| format!("{delta:+.1} s so far."),
    );
    (
        format!("{change} seen"),
        format!(
            "{so_far} Export the old version{} before it leaves the DVR.",
            by_deadline(body, zone, now),
        ),
        Tone::Notice,
    )
}

/// An export that finished, with where the clip went, or that failed, with why.
fn describe_export(notification: &Notification, body: &Value) -> (String, String, Tone) {
    let clip = clip_id(&notification.subject)
        .map_or_else(|| "Clip".to_string(), |id| format!("Clip {id}"));
    if notification.subject.split(':').nth(2) == Some("failed") {
        let why = capitalised(text(body, "error").trim_end_matches('.'));
        return (
            format!("{clip} export failed"),
            format!("{why}."),
            Tone::Bad,
        );
    }
    let name = text(body, "name");
    let details = match body["folder"].as_str() {
        Some(folder) => format!("{name} is in {folder}."),
        None => format!("{name} is built and waits in the work area."),
    };
    (format!("{clip} exported"), details, Tone::Good)
}

/// What a stream notification is about and how serious, from the event its subject names.
fn stream_event(subject: &str) -> (&'static str, Tone) {
    match subject.split(':').nth(2) {
        Some("ended") => ("Stream ended", Tone::Notice),
        Some("error") => ("Stream error", Tone::Bad),
        Some("recovered") => ("Stream recovered", Tone::Good),
        _ => ("Stream", Tone::Notice),
    }
}

fn describe_start(body: &Value) -> (String, String) {
    let requeued = number(body, "requeued");
    let jobs = if requeued == 0.0 {
        "No interrupted jobs to requeue.".to_string()
    } else {
        format!("Requeued {}.", count(requeued, "interrupted job"))
    };
    let ignored = body["ignored"].as_array().map_or(&[][..], Vec::as_slice);
    let problems = ignored
        .iter()
        .filter_map(Value::as_str)
        .map(|problem| format!("{}.", capitalised(problem)));
    let details = [jobs]
        .into_iter()
        .chain(problems)
        .collect::<Vec<_>>()
        .join("\n");
    (
        format!("Service started: dalsegno {}", text(body, "version")),
        details,
    )
}

/// A sweep that failed, which leaves the disk filling.
fn describe_sweep(body: &Value) -> (String, String) {
    let why = capitalised(text(body, "error").trim_end_matches('.'));
    (
        "Sweep failed".to_string(),
        format!("{why}. Fragments past retention stay on disk until a sweep succeeds."),
    )
}

/// What the last sweep removed and left free, once one has run.
fn sweep_line(body: &Value, zone: Tz) -> Option<String> {
    let sweep = &body["sweep"];
    let at = shown(sweep["at"].as_i64()?, zone)?;
    let free = sweep["free"].as_u64().map_or_else(String::new, |free| {
        format!(" and left {} free", size_text(free))
    });
    Some(format!(
        "The last sweep, at {at}, removed {} ({}){free}.",
        count(number(sweep, "fragments"), "fragment"),
        size_text(sweep["bytes"].as_u64().unwrap_or(0)),
    ))
}

/// One line for a stream in the summary.
fn summary_line(stream: &Value) -> String {
    let period = stream["period"].as_f64().map_or_else(
        || "no period yet".to_string(),
        |period| format!("period {period:.1} s"),
    );
    let stored = stream["stored"].as_u64().map_or_else(String::new, |bytes| {
        format!(", {} on disk", size_text(bytes))
    });
    format!(
        "- {}: {}, {period}, {} to fill, {} lost{stored}.",
        text(stream, "stream").replace('\n', " "),
        text(stream, "state"),
        count(number(stream, "open"), "fragment"),
        number(stream, "lost"),
    )
}

fn describe_summary(body: &Value, zone: Tz) -> (String, String) {
    let streams = body["streams"].as_array().map_or(&[][..], Vec::as_slice);
    let failed = body["failed"].as_array().map_or(&[][..], Vec::as_slice);
    let since = shown(number(body, "since") as i64, zone).unwrap_or_else(|| "unknown".to_string());
    let total: f64 = failed.iter().map(|kind| number(kind, "count")).sum();
    let failures = if failed.is_empty() {
        format!("No jobs failed since {since}.")
    } else {
        let kinds: Vec<String> = failed
            .iter()
            .map(|kind| format!("{} {}", text(kind, "kind"), number(kind, "count")))
            .collect();
        format!(
            "{} failed since {since}: {}.",
            count(total, "job"),
            kinds.join(", ")
        )
    };
    let lines: Vec<String> = if streams.is_empty() {
        vec!["No streams are being recorded.".to_string()]
    } else {
        streams.iter().map(summary_line).collect()
    };
    let details = lines
        .into_iter()
        .chain(sweep_line(body, zone))
        .chain([failures])
        .collect::<Vec<_>>()
        .join("\n");
    ("Daily summary".to_string(), details)
}

/// Words a notification: what happened and to which stream, the details, how serious it is,
/// and a link when a public URL is set. Times are those of `zone`.
pub fn render(
    notification: &Notification,
    public_url: Option<&str>,
    zone: Tz,
    now: i64,
) -> Message {
    let body: Value = serde_json::from_str(&notification.body).unwrap_or(Value::Null);
    let stream = Some(text(&body, "stream").to_string());
    let ((event, details), subject, tone) = match notification.kind.as_str() {
        CHANGE => {
            let (event, details, tone) = describe_change(notification, &body, zone, now);
            ((event, details), stream, tone)
        }
        DEADLINE => (
            (
                format!(
                    "DVR deadline of {}",
                    change_name(&notification.subject).to_lowercase()
                ),
                format!(
                    "Export the old version{} before it leaves the DVR.",
                    by_deadline(&body, zone, now),
                ),
            ),
            stream,
            Tone::Notice,
        ),
        STREAM => {
            let (event, tone) = stream_event(&notification.subject);
            let words = (event.to_string(), capitalised(text(&body, "message")));
            (words, stream, tone)
        }
        GAP => (
            (
                "Lost gap".to_string(),
                format!(
                    "{:.0} s of track {} left the DVR before it was fetched, so the recording \
                     has a hole that cannot be filled.",
                    number(&body, "seconds"),
                    number(&body, "itag"),
                ),
            ),
            stream,
            Tone::Bad,
        ),
        EXPORT => {
            let (event, details, tone) = describe_export(notification, &body);
            ((event, details), stream, tone)
        }
        SWEEP => (describe_sweep(&body), None, Tone::Bad),
        SERVICE => (describe_start(&body), None, start_tone(&body)),
        SUMMARY => (describe_summary(&body, zone), None, summary_tone(&body)),
        other => (
            (other.to_string(), notification.subject.clone()),
            None,
            Tone::Notice,
        ),
    };
    Message {
        event,
        subject,
        text: details,
        link: link(notification, public_url),
        tone,
    }
}

fn has_items(body: &Value, key: &str) -> bool {
    body[key].as_array().is_some_and(|items| !items.is_empty())
}

/// A start is good unless it left a setting off.
fn start_tone(body: &Value) -> Tone {
    if has_items(body, "ignored") {
        Tone::Notice
    } else {
        Tone::Good
    }
}

/// A summary is good unless a job failed or a fragment was lost.
fn summary_tone(body: &Value) -> Tone {
    let streams = body["streams"].as_array().map_or(&[][..], Vec::as_slice);
    let has_lost = streams.iter().any(|stream| number(stream, "lost") > 0.0);
    if has_items(body, "failed") || has_lost {
        Tone::Notice
    } else {
        Tone::Good
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use serde_json::json;

    /// Words a notification as an operator in Japan reads it.
    fn render(notification: &Notification, public_url: Option<&str>, now: i64) -> Message {
        super::render(notification, public_url, Tz::Asia__Tokyo, now)
    }

    /// 11/04 22:00 in Japan.
    const DEADLINE_MS: i64 = 1_793_797_200_000;
    const NOW: i64 = DEADLINE_MS - 48 * 3_600_000;

    fn notification(kind: &str, subject: &str, body: Value) -> Notification {
        Notification {
            id: 1,
            kind: kind.to_string(),
            subject: subject.to_string(),
            body: body.to_string(),
        }
    }

    fn provisional(deadline_ms: i64) -> Notification {
        let body = json!({
            "stream": "Example TV",
            "delta": 455.0,
            "dvr_deadline_at": deadline_ms,
        });
        notification(CHANGE, "change:7:provisional", body)
    }

    #[test]
    fn the_test_deadline_is_22_00_in_japan() {
        let at = DateTime::parse_from_rfc3339("2026-11-04T22:00:00+09:00").unwrap();

        assert_eq!(at.timestamp_millis(), DEADLINE_MS);
    }

    #[test]
    fn a_provisional_change_gives_the_deadline_and_the_time_left() {
        let message = render(&provisional(DEADLINE_MS), None, NOW);

        assert_eq!(message.title(), "Change 7 seen: Example TV");
        assert_eq!(
            message.text,
            "+455.0 s so far. Export the old version by 11/04 22:00 JST (48 hours left) before \
             it leaves the DVR."
        );
    }

    #[test]
    fn the_last_hour_is_not_rounded_away() {
        let one_hour = render(&provisional(NOW + 3_600_000), None, NOW);
        let minutes = render(&provisional(NOW + 600_000), None, NOW);
        let passed = render(&provisional(NOW - 1), None, NOW);

        assert!(one_hour.text.contains("(1 hour left)"), "{}", one_hour.text);
        assert!(
            minutes.text.contains("(under an hour left)"),
            "{}",
            minutes.text
        );
        assert!(passed.text.contains("(no time left)"), "{}", passed.text);
    }

    #[test]
    fn a_confirmed_change_gives_both_periods() {
        let body = json!({
            "stream": "Example TV",
            "old_period": 100.0,
            "new_period": 150.5,
            "regions": 1,
        });

        let message = render(&notification(CHANGE, "change:7:confirmed", body), None, NOW);

        assert_eq!(message.title(), "Change 7 confirmed: Example TV");
        assert_eq!(
            message.text,
            "The period went from 100.0 s to 150.5 s, with 1 region compared."
        );
    }

    #[test]
    fn a_change_with_no_length_yet_says_so() {
        let body = json!({ "stream": "Example TV", "delta": null, "dvr_deadline_at": DEADLINE_MS });

        let message = render(
            &notification(CHANGE, "change:7:provisional", body),
            None,
            NOW,
        );

        assert!(
            message
                .text
                .starts_with("Its length is not measured yet. Export"),
            "{}",
            message.text
        );
    }

    #[test]
    fn a_dismissed_change_is_good_news() {
        let body = json!({ "stream": "Example TV" });

        let message = render(&notification(CHANGE, "change:7:dismissed", body), None, NOW);

        assert_eq!(message.title(), "Change 7 dismissed: Example TV");
        assert_eq!(message.tone, Tone::Good);
        assert!(
            message.text.contains("nothing to export"),
            "{}",
            message.text
        );
    }

    #[test]
    fn a_change_links_to_its_screen_in_words() {
        let message = render(
            &notification(CHANGE, "change:7:confirmed", json!({})),
            Some("https://dalsegno.example/"),
            NOW,
        );

        assert_eq!(
            message.link,
            Some(Link {
                label: "Open change 7".to_string(),
                url: "https://dalsegno.example/changes/7".to_string(),
            })
        );
    }

    #[test]
    fn a_finished_export_says_where_the_clip_went() {
        let body = json!({
            "stream": "Example TV",
            "name": "Example TV 20261211-0935 Added (2026)",
            "folder": "/library/Example TV/Example TV 20261211-0935 Added (2026)",
        });

        let message = render(
            &notification(EXPORT, "clip:5:exported", body),
            Some("https://dalsegno.example"),
            NOW,
        );

        assert_eq!(message.title(), "Clip 5 exported: Example TV");
        assert_eq!(
            message.text,
            "Example TV 20261211-0935 Added (2026) is in \
             /library/Example TV/Example TV 20261211-0935 Added (2026)."
        );
        assert_eq!(message.tone, Tone::Good);
        assert_eq!(
            message.link,
            Some(Link {
                label: "Open clip 5".to_string(),
                url: "https://dalsegno.example/clips/5/export".to_string(),
            })
        );
    }

    #[test]
    fn a_built_export_left_in_the_work_area_says_so() {
        let body = json!({ "stream": "Example TV", "name": "Example TV 20261211" });

        let message = render(&notification(EXPORT, "clip:5:exported", body), None, NOW);

        assert_eq!(
            message.text,
            "Example TV 20261211 is built and waits in the work area."
        );
    }

    #[test]
    fn a_failed_export_says_why() {
        let body = json!({ "stream": "Example TV", "error": "the origin refused the range" });

        let message = render(&notification(EXPORT, "clip:5:failed:2002", body), None, NOW);

        assert_eq!(message.title(), "Clip 5 export failed: Example TV");
        assert_eq!(message.text, "The origin refused the range.");
        assert_eq!(message.tone, Tone::Bad);
    }

    #[test]
    fn a_deadline_gives_the_date_and_the_hours_left() {
        let body = json!({ "stream": "Example TV", "dvr_deadline_at": DEADLINE_MS });

        let message = render(
            &notification(DEADLINE, "change:7:deadline", body),
            Some("https://dalsegno.example"),
            NOW,
        );

        assert_eq!(message.title(), "DVR deadline of change 7: Example TV");
        assert_eq!(
            message.text,
            "Export the old version by 11/04 22:00 JST (48 hours left) before it leaves the DVR."
        );
        assert_eq!(message.link.unwrap().label, "Open change 7");
    }

    #[test]
    fn a_deadline_without_a_time_still_reads() {
        let body = json!({ "stream": "Example TV" });

        let message = render(
            &notification(DEADLINE, "change:7:deadline", body),
            None,
            NOW,
        );

        assert_eq!(
            message.text,
            "Export the old version before it leaves the DVR."
        );
    }

    #[test]
    fn a_stream_says_what_happened_and_links_to_the_streams() {
        let body = json!({ "stream": "Example TV", "message": "following failed: offline" });

        let message = render(
            &notification(STREAM, "stream:1:error:5", body),
            Some("https://dalsegno.example"),
            NOW,
        );

        assert_eq!(message.title(), "Stream error: Example TV");
        assert_eq!(message.text, "Following failed: offline");
        assert_eq!(
            message.link.unwrap().url,
            "https://dalsegno.example/streams"
        );
    }

    #[test]
    fn a_recovery_and_an_end_are_told_apart() {
        let body = json!({ "stream": "Example TV", "message": "x" });

        let recovered = render(
            &notification(STREAM, "stream:1:recovered:5", body.clone()),
            None,
            NOW,
        );
        let ended = render(&notification(STREAM, "stream:1:ended", body), None, NOW);

        assert_eq!(recovered.title(), "Stream recovered: Example TV");
        assert_eq!(ended.title(), "Stream ended: Example TV");
    }

    #[test]
    fn a_lost_gap_says_how_much_is_gone() {
        let body = json!({ "stream": "Example TV", "itag": 140, "seconds": 25.0 });

        let message = render(&notification(GAP, "gap:3:lost", body), None, NOW);

        assert_eq!(message.title(), "Lost gap: Example TV");
        assert!(
            message.text.starts_with("25 s of track 140"),
            "{}",
            message.text
        );
        assert!(
            message.text.contains("cannot be filled"),
            "{}",
            message.text
        );
    }

    #[test]
    fn a_start_gives_the_version_and_links_to_the_jobs() {
        let body = json!({ "version": "0.5.0", "requeued": 2 });

        let message = render(
            &notification(SERVICE, "service:started:1", body),
            Some("https://dalsegno.example"),
            NOW,
        );

        assert_eq!(message.title(), "Service started: dalsegno 0.5.0");
        assert_eq!(message.text, "Requeued 2 interrupted jobs.");
        assert_eq!(message.link.unwrap().label, "Open the jobs");
    }

    #[test]
    fn a_start_says_which_settings_it_left_off() {
        let body = json!({
            "version": "0.5.0",
            "requeued": 0,
            "ignored": ["the daily summary is off"],
        });

        let message = render(&notification(SERVICE, "service:started:1", body), None, NOW);

        assert_eq!(
            message.text,
            "No interrupted jobs to requeue.\nThe daily summary is off."
        );
    }

    #[test]
    fn a_start_counts_one_job_and_none() {
        let start = |requeued: u32| {
            let body = json!({ "version": "0.5.0", "requeued": requeued });
            render(&notification(SERVICE, "service:started:1", body), None, NOW).text
        };

        assert_eq!(start(1), "Requeued 1 interrupted job.");
        assert_eq!(start(0), "No interrupted jobs to requeue.");
    }

    #[test]
    fn a_summary_gives_a_line_per_stream_and_the_failures() {
        let body = json!({
            "since": DEADLINE_MS,
            "streams": [
                { "stream": "Example TV", "state": "recording", "period": 42244.7,
                  "open": 1, "lost": 0 },
                { "stream": "Example Radio", "state": "error", "period": null,
                  "open": 3, "lost": 2 },
            ],
            "failed": [{ "kind": "analysis", "count": 1 }, { "kind": "backfill", "count": 2 }],
        });

        let message = render(
            &notification(SUMMARY, "summary:2026-11-05", body),
            Some("https://dalsegno.example"),
            NOW,
        );

        assert_eq!(message.title(), "Daily summary");
        assert_eq!(
            message.text,
            "- Example TV: recording, period 42244.7 s, 1 fragment to fill, 0 lost.\n\
             - Example Radio: error, no period yet, 3 fragments to fill, 2 lost.\n\
             3 jobs failed since 11/04 22:00 JST: analysis 1, backfill 2."
        );
        let link = message.link.unwrap();
        assert_eq!(link.label, "Open the dashboard");
        assert_eq!(link.url, "https://dalsegno.example/");
    }

    #[test]
    fn a_summary_gives_the_last_sweep_and_each_streams_use_of_disk() {
        let summary = |free: Value| {
            let body = json!({
                "since": DEADLINE_MS,
                "streams": [{
                    "stream": "Example TV",
                    "state": "recording",
                    "period": 100.0,
                    "open": 0,
                    "lost": 0,
                    "stored": 3_u64 << 30,
                }],
                "sweep": {
                    "at": DEADLINE_MS,
                    "fragments": 1,
                    "bytes": 300 << 20,
                    "free": free,
                },
                "failed": [],
            });
            render(
                &notification(SUMMARY, "summary:2026-11-05", body),
                None,
                NOW,
            )
            .text
        };

        assert_eq!(
            summary(json!(5_u64 << 30)),
            "- Example TV: recording, period 100.0 s, 0 fragments to fill, 0 lost, 3.0 GiB on \
             disk.\n\
             The last sweep, at 11/04 22:00 JST, removed 1 fragment (300 MiB) and left 5.0 GiB \
             free.\n\
             No jobs failed since 11/04 22:00 JST."
        );
        assert!(summary(Value::Null).contains("removed 1 fragment (300 MiB).\n"));
    }

    #[test]
    fn a_failed_sweep_is_red_and_opens_the_jobs() {
        let body = json!({ "error": "read-only file system." });

        let message = render(
            &notification(SWEEP, "sweep:3:failed", body),
            Some("https://example.com"),
            NOW,
        );

        assert_eq!(
            (message.title().as_str(), message.tone),
            ("Sweep failed", Tone::Bad)
        );
        assert_eq!(
            message.text,
            "Read-only file system. Fragments past retention stay on disk until a sweep succeeds."
        );
        assert_eq!(message.link.unwrap().url, "https://example.com/jobs");
    }

    #[test]
    fn a_title_cannot_add_a_line_to_the_summary() {
        let body = json!({
            "since": DEADLINE_MS,
            "streams": [{ "stream": "Example\n- TV", "state": "recording" }],
            "failed": [],
        });

        let message = render(
            &notification(SUMMARY, "summary:2026-11-05", body),
            None,
            NOW,
        );

        assert!(
            message.text.starts_with("- Example - TV: recording"),
            "{}",
            message.text
        );
        assert_eq!(message.text.lines().count(), 2);
    }

    #[test]
    fn a_quiet_summary_says_so() {
        let body = json!({ "since": DEADLINE_MS, "streams": [], "failed": [] });

        let message = render(
            &notification(SUMMARY, "summary:2026-11-05", body),
            None,
            NOW,
        );

        assert_eq!(
            message.text,
            "No streams are being recorded.\nNo jobs failed since 11/04 22:00 JST."
        );
    }

    #[test]
    fn the_stream_is_kept_apart_from_what_happened() {
        let body = json!({ "stream": "Example TV", "itag": 140, "seconds": 25.0 });

        let message = render(&notification(GAP, "gap:3:lost", body), None, NOW);

        assert_eq!(message.event, "Lost gap");
        assert_eq!(message.subject.as_deref(), Some("Example TV"));
        assert_eq!(message.tone, Tone::Bad);
    }

    #[test]
    fn the_tone_follows_how_serious_it_is() {
        let tone = |kind: &str, subject: &str, body: Value| {
            render(&notification(kind, subject, body), None, NOW).tone
        };
        let quiet = json!({ "streams": [{ "lost": 0 }], "failed": [] });
        let lossy = json!({ "streams": [{ "lost": 2 }], "failed": [] });

        assert_eq!(tone(STREAM, "stream:1:recovered:5", json!({})), Tone::Good);
        assert_eq!(tone(STREAM, "stream:1:error:5", json!({})), Tone::Bad);
        assert_eq!(
            tone(CHANGE, "change:7:provisional", json!({})),
            Tone::Notice
        );
        assert_eq!(tone(SERVICE, "service:started:1", json!({})), Tone::Good);
        let ignored = json!({ "ignored": ["x"] });
        assert_eq!(tone(SERVICE, "service:started:1", ignored), Tone::Notice);
        assert_eq!(tone(SUMMARY, "summary:2026-11-05", quiet), Tone::Good);
        assert_eq!(tone(SUMMARY, "summary:2026-11-05", lossy), Tone::Notice);
    }

    #[test]
    fn a_start_and_a_summary_are_about_no_stream() {
        let start = render(
            &notification(SERVICE, "service:started:1", json!({ "version": "0.5.0" })),
            None,
            NOW,
        );

        assert_eq!(start.subject, None);
        assert_eq!(start.title(), "Service started: dalsegno 0.5.0");
    }

    #[test]
    fn an_unknown_kind_still_says_something() {
        let message = render(&notification("other", "x:1", json!({})), None, NOW);

        assert_eq!(
            (message.title().as_str(), message.text.as_str()),
            ("other", "x:1")
        );
        assert_eq!(message.link, None);
    }

    #[test]
    fn a_broken_body_still_says_something() {
        let broken = Notification {
            body: "{".to_string(),
            ..notification(STREAM, "stream:1:ended", json!({}))
        };

        let message = render(&broken, None, NOW);

        assert_eq!(message.title(), "Stream ended: unknown");
    }
}
