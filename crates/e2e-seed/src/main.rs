//! Fills a data directory with a synthetic stream for the Web UI's end-to-end tests: one program,
//! a version that looped for a cycle, a change that added a part, and the fragments around both,
//! made by ffmpeg in the shape the origin delivers (WebM with unknown-length segments). Nothing
//! here reaches YouTube, and the stream is left registered, so the service never follows it.

use anyhow::{Context, bail};
use dalsegno_app::acquisition::Library;
use dalsegno_app::export::find_tools;
use dalsegno_app::fetch::lock;
use dalsegno_io::fragments::FragmentStore;
use dalsegno_store::changes::{Confirmation, NewChange, NewRegion, NewVersion};
use dalsegno_store::database::Database;
use dalsegno_store::fragments::{FragmentRow, HeadSample};
use dalsegno_store::programs::NewProgram;
use dalsegno_store::retention::{HoldOwner, NewHold};
use dalsegno_store::samples::{SweepRecord, TrackSample};
use dalsegno_store::streams::NewStream;
use dalsegno_store::usage::Amount;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const VIDEO_ITAG: u32 = 248;
const AUDIO_ITAG: u32 = 251;
/// Fragments are long, so a few cover the stretches the tests need.
const FRAGMENT_SECONDS: f64 = 60.0;
const FIRST_FRAGMENT_TIME: f64 = 240.0;
const FRAGMENTS: u64 = 17;
/// The old version's cycle, which the old bar of the change shows.
const OLD_CYCLE_START: f64 = 300.0;
const OLD_PERIOD: f64 = 120.0;
/// Where the part was added, and how long it is.
const CHANGE_TIME: f64 = 1_080.0;
const ADDED_SECONDS: f64 = 30.0;
/// Black and silence together, where a person would cut.
const QUIET: [(f64, f64); 3] = [(298.0, 301.0), (418.0, 421.0), (1_105.0, 1_108.0)];
const DAY_MS: i64 = 86_400_000;
/// Days of samples before today, one for each daily sweep.
const SAMPLED_DAYS: u64 = 45;
const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

fn now_ms() -> anyhow::Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64)
}

/// An ffmpeg `enable` expression for the quiet stretches inside a fragment starting at `start`.
fn quiet_within(start: f64) -> String {
    let end = start + FRAGMENT_SECONDS;
    let parts: Vec<String> = QUIET
        .iter()
        .filter(|(from, to)| *to > start && *from < end)
        .map(|(from, to)| format!("between(t,{},{})", from - start, to - start))
        .collect();
    if parts.is_empty() {
        "0".to_string()
    } else {
        parts.join("+")
    }
}

/// Makes one fragment of one track, as the origin would deliver it.
fn fragment(ffmpeg: &Path, work: &Path, is_video: bool, start: f64) -> anyhow::Result<Vec<u8>> {
    let quiet = quiet_within(start);
    let output = work.join(if is_video { "v.webm" } else { "a.webm" });
    let source = if is_video {
        format!("testsrc=s=64x64:r=10:d={FRAGMENT_SECONDS}")
    } else {
        format!("sine=f=440:d={FRAGMENT_SECONDS}")
    };
    let (filter_flag, filter, codec) = if is_video {
        (
            "-vf",
            format!("drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='{quiet}'"),
            &["-c:v", "libvpx-vp9", "-deadline", "realtime"][..],
        )
    } else {
        (
            "-af",
            format!("volume=0:enable='{quiet}'"),
            &["-c:a", "libopus", "-b:a", "48k", "-vbr", "off"][..],
        )
    };
    let status = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &source,
            filter_flag,
            &filter,
        ])
        .args(["-output_ts_offset", &start.to_string()])
        .args(codec)
        .args(["-live", "1", "-f", "webm"])
        .arg(&output)
        .status()
        .context("ffmpeg did not run")?;
    if !status.success() {
        bail!("ffmpeg could not make the fragment at {start} s");
    }
    Ok(std::fs::read(&output)?)
}

/// Stores every fragment of both tracks, fetched now and held by the change, as a prefetch
/// would leave them, so the sweep at start keeps them.
fn store_fragments(
    data: &Path,
    database: &Database,
    stream: i64,
    change: i64,
    now: i64,
) -> anyhow::Result<()> {
    let ffmpeg = find_tools()?.ffmpeg;
    let work = data.join("seed");
    std::fs::create_dir_all(&work)?;
    let store = FragmentStore::new(data);
    for sq in 0..FRAGMENTS {
        let start = FIRST_FRAGMENT_TIME + sq as f64 * FRAGMENT_SECONDS;
        for (itag, is_video) in [(VIDEO_ITAG, true), (AUDIO_ITAG, false)] {
            let bytes = fragment(&ffmpeg, &work, is_video, start)?;
            store.write(stream, itag, sq, &bytes)?;
            database.put_fragment(&FragmentRow {
                stream_id: stream,
                itag,
                sq,
                stream_time: start,
                duration: FRAGMENT_SECONDS,
                size: bytes.len() as u64,
                fetched_at: now,
            })?;
        }
    }
    for itag in [VIDEO_ITAG, AUDIO_ITAG] {
        database.insert_hold(&NewHold {
            stream_id: stream,
            itag,
            sq_first: 0,
            sq_last: FRAGMENTS - 1,
            owner: HoldOwner::Change(change),
        })?;
    }
    std::fs::remove_dir_all(&work)?;
    Ok(())
}

/// Records the stream, its program, both versions and the confirmed change between them, and
/// returns the stream and the change.
fn record_change(database: &Database, now: i64) -> anyhow::Result<(i64, i64)> {
    let stream = database.insert_stream(&NewStream {
        video_id: "e2eSTREAM01".to_string(),
        title: "Example TV".to_string(),
        channel_id: None,
        channel_name: Some("Example TV".to_string()),
        thumbnail_url: None,
        video_itag: Some(VIDEO_ITAG),
        audio_itag: AUDIO_ITAG,
        fragment_len: FRAGMENT_SECONDS,
        registered_at: now - (SAMPLED_DAYS as i64 + 1) * DAY_MS,
    })?;
    let program = database.insert_program(&NewProgram {
        short_name: "Example TV".to_string(),
        channel_id: None,
        name_template: "{name} {datetime}{suffix} ({year})".to_string(),
        addition_suffix: "Added".to_string(),
        artist: None,
        content_date: None,
        description: None,
        audio_language: None,
        output_dir: "Example TV".to_string(),
    })?;
    database.link_stream_to_program(stream, program)?;
    let version = |anchor_time: f64, period: f64, on_air_from: f64| NewVersion {
        program_id: program,
        stream_id: stream,
        period,
        anchor_time,
        seen_at: now - DAY_MS,
        on_air_from,
    };
    let old = database.insert_version(&version(OLD_CYCLE_START, OLD_PERIOD, 0.0))?;
    let new_period = OLD_PERIOD + ADDED_SECONDS;
    let new = database.insert_version(&version(CHANGE_TIME, new_period, CHANGE_TIME))?;
    database.supersede_version(old, CHANGE_TIME, CHANGE_TIME - OLD_PERIOD)?;
    let change = database.insert_change(&NewChange {
        program_id: program,
        stream_id: stream,
        detected_at: now - DAY_MS / 24,
        old_version_id: old,
        start_time: CHANGE_TIME,
        delta: ADDED_SECONDS,
        dvr_deadline_at: now + 4 * DAY_MS,
    })?;
    let added_end = CHANGE_TIME + ADDED_SECONDS;
    database.confirm_change(&Confirmation {
        change_id: change,
        new_version_id: new,
        checks: "[]".to_string(),
        boundaries: "[]".to_string(),
        regions: vec![
            NewRegion {
                class: "new".to_string(),
                start: CHANGE_TIME,
                end: added_end,
                match_version: None,
                match_start: None,
            },
            NewRegion {
                class: "existing".to_string(),
                start: added_end,
                end: added_end + OLD_PERIOD,
                match_version: Some(old),
                match_start: Some(OLD_CYCLE_START),
            },
        ],
    })?;
    let head_time = FIRST_FRAGMENT_TIME + FRAGMENTS as f64 * FRAGMENT_SECONDS;
    database.put_head_sample(&HeadSample {
        stream_id: stream,
        observed_at: now,
        head_sq: FRAGMENTS,
        head_time,
    })?;
    Ok((stream, change))
}

fn amount(bytes: u64) -> Amount {
    Amount {
        fragments: bytes / MIB,
        bytes,
    }
}

/// Records a sweep a day as weeks of recording would leave them: audio grows to its 14 days, a
/// version's video joins every ten days, and a change holds video for a while.
fn record_sweeps(database: &mut Database, stream: i64, now: i64) -> anyhow::Result<()> {
    for day in 0..SAMPLED_DAYS {
        let version = (1 + day / 10) * 2 * GIB;
        let change = if (18..26).contains(&day) { 5 * GIB } else { 0 };
        let audio = day.min(14) * 1_200 * MIB;
        let track = |itag, version_only, held, unheld| TrackSample {
            itag,
            held: amount(held),
            version_only: amount(version_only),
            unheld: amount(unheld),
        };
        let samples = [
            (stream, track(VIDEO_ITAG, version, version + change, 0)),
            (stream, track(AUDIO_ITAG, 0, 0, audio)),
        ];
        let sweep = SweepRecord {
            at: now - (SAMPLED_DAYS - day) as i64 * DAY_MS,
            removed: amount(if day < 14 { 0 } else { 1_200 * MIB }),
            free: Some(120 * GIB - version - change - audio),
        };
        database.record_sweep(&sweep, &samples)?;
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let data: PathBuf = std::env::args_os()
        .nth(1)
        .context("give the data directory")?
        .into();
    let library = Library::open(&data)?;
    let shared = library.database();
    let mut database = lock(&shared)?;
    let now = now_ms()?;
    let (stream, change) = record_change(&database, now)?;
    store_fragments(&data, &database, stream, change, now)?;
    record_sweeps(&mut database, stream, now)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_quiet_stretches_inside_a_fragment_are_enabled() {
        assert_eq!(quiet_within(240.0), "between(t,58,61)");
        assert_eq!(quiet_within(300.0), "between(t,-2,1)");
        assert_eq!(quiet_within(1_080.0), "between(t,25,28)");
        assert_eq!(quiet_within(600.0), "0");
    }
}
