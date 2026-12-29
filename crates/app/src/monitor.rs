//! One pass of analysis over a stream's stored envelope (D-08, D-25).
//!
//! The database is locked to read and to write, and not during the CPU work between, so a pass
//! never holds up following.

use crate::comparison::old_cycle_start;
use crate::error::AcquireError;
use crate::export::CANDIDATE_MARGIN_SECONDS;
use crate::fetch::{SharedDatabase, lock};
use crate::lifecycle::{PrefetchTarget, ensure_program};
use crate::notify::CHANGE;
use crate::offline::CLIP_THRESHOLD;
use dalsegno_core::analysis::{
    Diff, DiffConfig, KnownClip, LagRun, Match, PeriodConfig, PeriodEstimate, Prepared, Region,
    RegionClass, RunKind, Series, Signal, TrackConfig, VersionCycle, compare, detect_signals,
    estimate_period, lag_bounds, locate_clip, summarise, track,
};
use dalsegno_core::features::BIN_RATE;
use dalsegno_store::changes::{
    AnalysisState, Confirmation, Dismissal, NewChange, NewRegion, NewVersion, OpenChange,
    StoredRun, VersionRow,
};
use dalsegno_store::database::Database;
use dalsegno_store::features::{ENVELOPE_FEATURE, EnvelopeRow};
use dalsegno_store::retention::{HoldOwner, NewHold};
use dalsegno_store::streams::StreamRow;
use serde::Serialize;
use serde_json::json;

/// The DVR window, which is how much history a pass can need.
const HISTORY_SECONDS: f64 = 120.0 * 3600.0;
/// Each pass goes over the end of the last one, as a signal needs the points before it.
const OVERLAP_SECONDS: f64 = 3600.0;
/// A cycle counts as seen this long after it could have ended.
const CYCLE_MARGIN_SECONDS: f64 = 600.0;
/// Net changes this close are one change.
const DELTA_TOLERANCE: f64 = 5.0;
/// The end of the data that shows the lag now. A cycle counts as seen this long after it ended, so
/// a skip that opened the change lies further back than one cycle.
const SETTLED_SECONDS: f64 = 600.0;
/// Video is fetched this far either side of a change.
const PREFETCH_MARGIN_SECONDS: f64 = 300.0;
pub(crate) const DVR_MS: i64 = 120 * 3600 * 1000;
/// A change is confirmed with a failed check rather than left with less of the DVR than this, as
/// its video must still be there to export.
const LAST_CHANCE_MS: i64 = 24 * 3600 * 1000;
const MILLIS_PER_SECOND: f64 = 1_000.0;
/// A version's audio is held this far either side of its cycle, as comparison reads past the seam
/// (D-11).
const HOLD_MARGIN_SECONDS: f64 = 600.0;

/// What a pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct MonitorReport {
    /// The period, if there is one.
    pub period: Option<f64>,
    /// The change this pass opened.
    pub opened: Option<i64>,
    /// The change this pass confirmed.
    pub confirmed: Option<i64>,
    /// The change this pass closed as no change.
    pub dismissed: Option<i64>,
}

fn read_history(database: &Database, stream_id: i64) -> Result<Option<Series>, AcquireError> {
    let Some(last) = database.envelope_last_bin(stream_id)? else {
        return Ok(None);
    };
    let first = last.saturating_sub((HISTORY_SECONDS * BIN_RATE) as u64);
    Ok(series_of(database.envelope_rows_since(stream_id, first)?))
}

/// Joins envelope rows into one series, with holes where rows are missing.
fn series_of(rows: Vec<EnvelopeRow>) -> Option<Series> {
    let start = rows.first()?.first_bin;
    let end = rows
        .iter()
        .map(|row| row.first_bin + row.values.len() as u64)
        .max()
        .unwrap_or(start);
    let length = (end - start) as usize;
    let mut series = Series {
        start_time: start as f64 / BIN_RATE,
        rate: BIN_RATE,
        values: vec![0.0; length],
        valid: vec![false; length],
    };
    for row in rows {
        let offset = (row.first_bin - start) as usize;
        let span = offset..offset + row.values.len();
        series.values[span.clone()].copy_from_slice(&row.values);
        series.valid[span].fill(true);
    }
    Some(series)
}

/// The change signals of a pass, reduced to what the lifecycle needs.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    first: f64,
    last: f64,
    delta: Option<f64>,
    range: (f64, f64),
}

fn summarise_signals(signals: &[Signal]) -> Option<Seen> {
    signals.iter().fold(None, |seen, signal| {
        let (start, end, delta) = match *signal {
            Signal::LagShift { start, delta, .. } => (start, start, Some(delta)),
            Signal::Unmatched { start, end } => (start, end, None),
            Signal::LostTrack { .. } => return seen,
        };
        Some(match seen {
            None => Seen {
                first: start,
                last: start,
                delta,
                range: (start, end),
            },
            Some(earlier) => Seen {
                first: earlier.first.min(start),
                last: earlier.last.max(start),
                delta: delta.or(earlier.delta),
                range: (earlier.range.0.min(start), earlier.range.1.max(end)),
            },
        })
    })
}

fn kind_text(kind: RunKind) -> &'static str {
    match kind {
        RunKind::Lag => "lag",
        RunKind::Outlier => "outlier",
        RunKind::Unmatched => "unmatched",
        RunKind::NoData => "no_data",
    }
}

fn stored_runs(runs: &[LagRun]) -> Vec<StoredRun> {
    runs.iter()
        .map(|run| StoredRun {
            start: run.start,
            end: run.end,
            kind: kind_text(run.kind),
            lag: run.lag,
        })
        .collect()
}

fn class_text(region: &Region) -> Result<String, AcquireError> {
    let value = serde_json::to_value(region.class).map_err(|_| AcquireError::Task)?;
    value.as_str().map(str::to_string).ok_or(AcquireError::Task)
}

fn to_json<T: Serialize>(value: &T) -> Result<String, AcquireError> {
    serde_json::to_string(value).map_err(|_| AcquireError::Task)
}

/// What a pass works on, once the stream's state is read.
struct Pass<'a> {
    database: &'a SharedDatabase,
    row: &'a StreamRow,
    data: &'a Prepared,
    now: i64,
}

/// Runs one pass for a stream.
pub fn run_pass(
    database: &SharedDatabase,
    row: &StreamRow,
    now: i64,
) -> Result<MonitorReport, AcquireError> {
    let (series, period, state, program) = {
        let database = lock(database)?;
        (
            read_history(&database, row.id)?,
            database.stream_period(row.id)?,
            database.analysis_state(row.id)?,
            ensure_program(&database, row)?.id,
        )
    };
    let Some(series) = series else {
        return Ok(MonitorReport::default());
    };
    let data = Prepared::new(&series);
    let pass = Pass {
        database,
        row,
        data: &data,
        now,
    };
    let Some(period) = period else {
        return pass.find_first_period(program);
    };
    let seen = pass.track(period, state)?;
    let report = MonitorReport {
        period: Some(period),
        ..MonitorReport::default()
    };
    pass.follow_change(program, period, seen, report)
}

impl Pass<'_> {
    /// Tracks what is new, stores it, and returns the signals.
    fn track(
        &self,
        period: f64,
        state: Option<AnalysisState>,
    ) -> Result<Option<Seen>, AcquireError> {
        let config = TrackConfig::default();
        let end = self.data.end_time() - config.window;
        let from = state
            .map_or(end - period, |state| state.tracked_until - OVERLAP_SECONDS)
            .max(self.data.time_of(0));
        let widened = state.is_some_and(|state| state.widened);
        let points = track(self.data, period, from..end, &config, widened);
        let runs = summarise(&points, &config);
        let signals = detect_signals(self.data, &runs, period, &config);
        let tracking = AnalysisState {
            tracked_until: end,
            widened: signals
                .iter()
                .any(|signal| matches!(signal, Signal::LostTrack { .. })),
        };
        let stored = stored_runs(&runs);
        lock(self.database)?
            .atomically(|database| database.save_tracking(self.row.id, from, &stored, tracking))?;
        Ok(summarise_signals(&signals))
    }

    fn follow_change(
        &self,
        program: i64,
        period: f64,
        seen: Option<Seen>,
        report: MonitorReport,
    ) -> Result<MonitorReport, AcquireError> {
        let database = lock(self.database)?;
        let version = database.atomically(|database| {
            current_or_first_version(database, self.row, program, self.data, period, self.now)
        })?;
        let Some(version) = version else {
            return Ok(report);
        };
        let Some(change) = database.open_change(program)? else {
            let Some(seen) = seen else {
                drop(database);
                return self.follow_slip(period, report);
            };
            let opened = Some(self.open(&database, program, version, seen)?);
            return Ok(MonitorReport { opened, ..report });
        };
        let change = with_later_signal(&database, change, seen)?;
        drop(database);
        Ok(match self.try_close(program, period, change, version)? {
            Some(Closed::Confirmed(id)) => MonitorReport {
                confirmed: Some(id),
                ..report
            },
            Some(Closed::Dismissed(id)) => MonitorReport {
                dismissed: Some(id),
                ..report
            },
            None => report,
        })
    }

    /// Follows a slip of playback, which is no change but moves the lag.
    fn follow_slip(
        &self,
        period: f64,
        report: MonitorReport,
    ) -> Result<MonitorReport, AcquireError> {
        let Some(slipped) = self.drifted_period(period) else {
            return Ok(report);
        };
        lock(self.database)?.set_stream_period(self.row.id, slipped)?;
        tracing::info!(stream = self.row.id, period, slipped, "playback slipped");
        Ok(MonitorReport {
            period: Some(slipped),
            ..report
        })
    }

    fn find_first_period(&self, program: i64) -> Result<MonitorReport, AcquireError> {
        let estimate = estimate_period(self.data, &PeriodConfig::default());
        let database = lock(self.database)?;
        match estimate {
            PeriodEstimate::Found { period, .. } => {
                // Tracking starts here, or the first change would be dated by the next pass.
                let tracking = AnalysisState {
                    tracked_until: self.data.end_time() - TrackConfig::default().window,
                    widened: false,
                };
                database.atomically(|database| {
                    database.set_stream_period(self.row.id, period)?;
                    database.save_tracking(self.row.id, tracking.tracked_until, &[], tracking)?;
                    current_or_first_version(
                        database, self.row, program, self.data, period, self.now,
                    )?;
                    Ok::<_, AcquireError>(())
                })?;
                tracing::info!(stream = self.row.id, period, "period found");
                Ok(MonitorReport {
                    period: Some(period),
                    ..MonitorReport::default()
                })
            }
            PeriodEstimate::NoPeriod { testable_up_to } => {
                database.set_testable_period(self.row.id, testable_up_to)?;
                Ok(MonitorReport::default())
            }
        }
    }

    /// Opens a change, with its notification and its prefetch, or none of them.
    fn open(
        &self,
        database: &Database,
        program: i64,
        version: VersionRow,
        seen: Seen,
    ) -> Result<i64, AcquireError> {
        // The DVR expires oldest-first, so the old version's last cycle binds (D-23).
        let last_cycle_start = seen.first - version.period;
        let age_ms = ((self.data.end_time() - last_cycle_start) * MILLIS_PER_SECOND) as i64;
        let change = NewChange {
            program_id: program,
            stream_id: self.row.id,
            detected_at: self.now,
            old_version_id: version.id,
            start_time: seen.first,
            delta: seen.delta.unwrap_or(0.0),
            dvr_deadline_at: self.now + DVR_MS - age_ms,
        };
        let body = to_json(&json!({
            "stream": self.row.stream.title,
            "started_at": seen.first,
            "delta": seen.delta,
            "dvr_deadline_at": change.dvr_deadline_at,
        }))?;
        database.atomically(|database| {
            let id = database.insert_change(&change)?;
            let subject = format!("change:{id}:provisional");
            database.enqueue_notification(CHANGE, &subject, &body, self.now)?;
            let around = (
                seen.range.0 - PREFETCH_MARGIN_SECONDS,
                seen.range.1 + PREFETCH_MARGIN_SECONDS,
            );
            queue_prefetch(database, self.row, id, around, self.now)?;
            Ok::<_, AcquireError>(id)
        })
    }

    /// Closes a change once a whole cycle has passed without another signal: dismissed when
    /// that cycle is the old version, confirmed when every check passed. A failed check says
    /// neither, so the change waits for another cycle, as long as the DVR leaves time.
    fn try_close(
        &self,
        program: i64,
        period: f64,
        change: OpenChange,
        version: VersionRow,
    ) -> Result<Option<Closed>, AcquireError> {
        let old = lock(self.database)?
            .version(change.old_version_id)?
            .unwrap_or(version);
        let old = VersionRow {
            period: corrected_period(old.period, period),
            ..old
        };
        let Some(mut closing) = compare_cycles(self.data, period, &change, &old) else {
            return Ok(None);
        };
        if is_no_change(&closing, old.period) {
            return self.dismiss(change, &closing, period).map(Some);
        }
        if !is_checked(&closing.diff) && self.can_wait(&change, closing.period) {
            return self.wait_a_cycle(&change, &closing).map(|()| None);
        }
        self.search_history(program, &old, &mut closing)?;
        self.confirm(program, change, old, closing)
            .map(|id| Some(Closed::Confirmed(id)))
    }

    /// Looks for what is still new in the registered clips and in each version before `old`, the
    /// newest first. One version is in memory at a time.
    fn search_history(
        &self,
        program: i64,
        old: &VersionRow,
        closing: &mut Closing,
    ) -> Result<(), AcquireError> {
        if !closing.diff.is_searchable() {
            return Ok(());
        }
        let (versions, clips) = {
            let database = lock(self.database)?;
            (
                database.versions_before(old.id, program, self.row.id)?,
                database.known_clip_values(program, ENVELOPE_FEATURE)?,
            )
        };
        let cycle = closing.start..closing.start + closing.period;
        let known: Vec<KnownClip> = clips
            .into_iter()
            .map(|values| Prepared::new(&Series::complete(0.0, BIN_RATE, values)))
            .flat_map(|clip| locate_clip(self.data, &clip, cycle.clone(), CLIP_THRESHOLD))
            .collect();
        closing.diff.name_known(&known);
        let config = DiffConfig::default();
        for version in versions {
            if !closing.diff.is_searchable() {
                break;
            }
            let margin = config.window;
            let first = ((version.anchor_time - margin).max(0.0) * BIN_RATE) as u64;
            let end = ((version.anchor_time + version.period + margin) * BIN_RATE) as u64;
            let rows = lock(self.database)?.envelope_rows_between(self.row.id, first, end)?;
            let Some(series) = series_of(rows) else {
                continue;
            };
            let data = Prepared::new(&series);
            let older = VersionCycle {
                id: version.id,
                data: &data,
                start: version.anchor_time,
                period: version.period,
            };
            closing
                .diff
                .search_older(self.data, &older, &known, &config);
        }
        Ok(())
    }

    /// Whether a comparison a cycle from now still leaves time to export the change.
    fn can_wait(&self, change: &OpenChange, period: f64) -> bool {
        let next = self.now + (period * MILLIS_PER_SECOND) as i64;
        change
            .dvr_deadline_at
            .is_some_and(|deadline| next + LAST_CHANCE_MS < deadline)
    }

    /// Keeps a change open until a whole cycle from here has been seen.
    fn wait_a_cycle(&self, change: &OpenChange, closing: &Closing) -> Result<(), AcquireError> {
        let until = self.data.end_time();
        lock(self.database)?.update_change_signal(change.id, until, change.last_delta)?;
        let failed: Vec<&str> = closing
            .diff
            .checks
            .iter()
            .filter(|check| !check.passed)
            .map(|check| check.name.as_str())
            .collect();
        tracing::info!(
            stream = self.row.id,
            change = change.id,
            ?failed,
            "change left open for another cycle, as its comparison failed a check"
        );
        Ok(())
    }

    /// Returns the lag that the end of the data plays at, when it is not `period` but as close as
    /// measurement allows.
    ///
    /// A period measured across a skip is off by its length. Kept, it would signal the true lag as
    /// a change in every cycle to come.
    fn drifted_period(&self, period: f64) -> Option<f64> {
        let config = TrackConfig::default();
        let end = self.data.end_time() - config.window;
        let points = track(
            self.data,
            period,
            end - SETTLED_SECONDS..end,
            &config,
            false,
        );
        let tolerance = config.slip_tolerance;
        let near: Vec<f64> = points
            .iter()
            .filter_map(|point| match point.found {
                Match::Lag { lag, .. } if (lag - period).abs() <= tolerance => Some(lag),
                _ => None,
            })
            .collect();
        let lag = *near.get(near.len() / 2)?;
        let agreeing = near
            .iter()
            .filter(|other| (*other - lag).abs() <= config.lag_tolerance)
            .count();
        let is_settled = 2 * agreeing > points.len();
        (is_settled && (lag - period).abs() > config.lag_tolerance).then_some(lag)
    }

    /// Closes a change whose closing cycle is the old version, keeping the version. `period` is
    /// what tracking follows, and moves only when it had drifted.
    fn dismiss(
        &self,
        change: OpenChange,
        closing: &Closing,
        period: f64,
    ) -> Result<Closed, AcquireError> {
        let drifted = self.drifted_period(period);
        let dismissal = Dismissal {
            change_id: change.id,
            checks: to_json(&closing.diff.checks)?,
            regions: stored_regions(&closing.diff)?,
        };
        let body = to_json(&json!({ "stream": self.row.stream.title }))?;
        let now = self.now;
        lock(self.database)?.atomically(|database| {
            database.dismiss_change(&dismissal)?;
            if let Some(period) = drifted {
                database.set_stream_period(self.row.id, period)?;
            }
            let subject = format!("change:{}:dismissed", change.id);
            database.enqueue_notification(CHANGE, &subject, &body, now)?;
            Ok::<_, AcquireError>(())
        })?;
        tracing::info!(
            stream = self.row.id,
            change = change.id,
            "change dismissed, as a whole cycle matched the old version"
        );
        Ok(Closed::Dismissed(change.id))
    }

    /// Confirms a change. Its version, comparison and notification are written together.
    fn confirm(
        &self,
        program: i64,
        change: OpenChange,
        old: VersionRow,
        closing: Closing,
    ) -> Result<i64, AcquireError> {
        let regions = stored_regions(&closing.diff)?;
        let checks = to_json(&closing.diff.checks)?;
        let boundaries = to_json(&closing.diff.video_boundaries)?;
        let body = to_json(&json!({
            "stream": self.row.stream.title,
            "old_period": old.period,
            "new_period": closing.period,
            "regions": regions.len(),
        }))?;
        let (row, now) = (self.row, self.now);
        lock(self.database)?.atomically(|database| {
            let new_version = database.insert_version(&NewVersion {
                program_id: program,
                stream_id: row.id,
                period: closing.period,
                anchor_time: closing.start,
                seen_at: now,
                on_air_from: change.start_time,
            })?;
            let last_cycle_start = change.start_time - old.period;
            database.supersede_version(old.id, change.start_time, last_cycle_start)?;
            database.set_stream_period(row.id, closing.period)?;
            database.confirm_change(&Confirmation {
                change_id: change.id,
                new_version_id: new_version,
                checks,
                boundaries,
                regions,
            })?;
            let subject = format!("change:{}:confirmed", change.id);
            database.enqueue_notification(CHANGE, &subject, &body, now)?;
            hold_cycle(database, row, new_version, closing.start, closing.period)?;
            queue_new_regions(database, row, change.id, &closing.diff.regions, now)
        })?;
        tracing::info!(
            stream = row.id,
            change = change.id,
            old = old.period,
            new = closing.period,
            "period changed"
        );
        Ok(change.id)
    }
}

/// Returns the version on air, recording the first one when a program has none yet. Run this in a
/// transaction, so that no version is left without its hold.
fn current_or_first_version(
    database: &Database,
    row: &StreamRow,
    program: i64,
    data: &Prepared,
    period: f64,
    now: i64,
) -> Result<Option<VersionRow>, AcquireError> {
    if let Some(version) = database.current_version(program)? {
        return Ok(Some(version));
    }
    let anchor = data.end_time() - period;
    if anchor < data.time_of(0) {
        return Ok(None);
    }
    let version = database.insert_version(&NewVersion {
        program_id: program,
        stream_id: row.id,
        period,
        anchor_time: anchor,
        seen_at: now,
        on_air_from: anchor,
    })?;
    hold_cycle(database, row, version, anchor, period)?;
    Ok(database.current_version(program)?)
}

/// Queues the video of a stretch of a change, in stream time, when its audio is stored to
/// place it.
fn queue_prefetch(
    database: &Database,
    row: &StreamRow,
    change: i64,
    (from, to): (f64, f64),
    now: i64,
) -> Result<(), AcquireError> {
    let audio = row.stream.audio_itag;
    let first = database.fragment_at_time(row.id, audio, from)?;
    let last = database.fragment_at_time(row.id, audio, to)?;
    if let (Some(first), Some(last), Some(_)) = (first, last, row.stream.video_itag) {
        let target = PrefetchTarget {
            stream: row.stream.video_id.clone(),
            change,
            first,
            last,
        };
        database.enqueue_job(&target.job()?, now)?;
    }
    Ok(())
}

/// Queues the video of each new or returning region where it first aired, with the margins the boundary
/// editor looks at, as the prefetch at the signal may not reach a region that aired later.
fn queue_new_regions(
    database: &Database,
    row: &StreamRow,
    change: i64,
    regions: &[Region],
    now: i64,
) -> Result<(), AcquireError> {
    regions
        .iter()
        .filter(|region| matches!(region.class, RegionClass::New | RegionClass::Revival))
        .try_for_each(|region| {
            let around = (
                region.start - CANDIDATE_MARGIN_SECONDS,
                region.end + CANDIDATE_MARGIN_SECONDS,
            );
            queue_prefetch(database, row, change, around, now)
        })
}

fn with_later_signal(
    database: &Database,
    change: OpenChange,
    seen: Option<Seen>,
) -> Result<OpenChange, AcquireError> {
    let Some(seen) = seen else {
        return Ok(change);
    };
    // A settled lag keeps signalling from the start of each pass, so only a new delta counts.
    let has_new_delta = seen
        .delta
        .is_some_and(|delta| (delta - change.last_delta).abs() > DELTA_TOLERANCE);
    let is_later = seen.delta.is_none() && seen.last > change.last_signal_time;
    if !has_new_delta && !is_later {
        return Ok(change);
    }
    let delta = seen.delta.unwrap_or(change.last_delta);
    database.update_change_signal(change.id, seen.last, delta)?;
    Ok(OpenChange {
        last_signal_time: seen.last,
        last_delta: delta,
        ..change
    })
}

/// The comparison that closes a change.
struct Closing {
    period: f64,
    start: f64,
    diff: Diff,
}

/// Returns the period to compare an old version at: what tracking follows, when that is as close as
/// measurement allows.
///
/// A version keeps the period it was first measured with, which is off by the length of a skip when
/// it was measured across one. Tracking is corrected since, and audio that is read one period back
/// has to be read at the right place.
fn corrected_period(recorded: f64, followed: f64) -> f64 {
    let is_close = (recorded - followed).abs() <= TrackConfig::default().slip_tolerance;
    if is_close { followed } else { recorded }
}

/// How a change was closed.
enum Closed {
    Confirmed(i64),
    Dismissed(i64),
}

/// Whether the closing cycle is the old version again: every region found in it, in its order,
/// every check passed, and the period moved by no more than measurement allows.
fn is_no_change(closing: &Closing, old_period: f64) -> bool {
    let diff = &closing.diff;
    let is_all_existing = !diff.regions.is_empty()
        && diff
            .regions
            .iter()
            .all(|region| region.class == RegionClass::Existing && !region.moved);
    let tolerance = DiffConfig::default().check_tolerance;
    is_all_existing && is_checked(diff) && (closing.period - old_period).abs() <= tolerance
}

/// Whether the regions explain the change of period.
fn is_checked(diff: &Diff) -> bool {
    diff.checks.iter().all(|check| check.passed)
}

fn compare_cycles(
    data: &Prepared,
    period: f64,
    change: &OpenChange,
    old: &VersionRow,
) -> Option<Closing> {
    let bounds = lag_bounds(period);
    let search = PeriodConfig {
        min_period: bounds.start.max(PeriodConfig::default().min_period),
        max_period: bounds.end,
        ..PeriodConfig::default()
    };
    let PeriodEstimate::Found { period: new, .. } = estimate_period(data, &search) else {
        return None;
    };
    let is_cycle_seen = data.end_time() >= change.last_signal_time + new + CYCLE_MARGIN_SECONDS;
    let old_start = old_cycle_start(change.start_time, old.period);
    if !is_cycle_seen || old_start < data.time_of(0) {
        return None;
    }
    let config = DiffConfig::default();
    let start = data.end_time() - new - config.window;
    let versions = [VersionCycle {
        id: old.id,
        data,
        start: old_start,
        period: old.period,
    }];
    Some(Closing {
        period: new,
        start,
        diff: compare(data, start, new, &versions, &[], &config),
    })
}

/// Holds the audio of a version's cycle for good, with a margin either side, when the cycle is
/// stored. Most of the margin after it has yet to be recorded, so margins are counted in fragments.
fn hold_cycle(
    database: &Database,
    row: &StreamRow,
    version: i64,
    start: f64,
    period: f64,
) -> Result<(), AcquireError> {
    let audio = row.stream.audio_itag;
    let first = database.fragment_at_time(row.id, audio, start)?;
    let last = database.fragment_at_time(row.id, audio, start + period)?;
    if let (Some(first), Some(last)) = (first, last) {
        let margin = (HOLD_MARGIN_SECONDS / row.stream.fragment_len).ceil() as u64;
        database.insert_hold(&NewHold {
            stream_id: row.id,
            itag: audio,
            sq_first: first.saturating_sub(margin),
            sq_last: last.saturating_add(margin),
            owner: HoldOwner::Version(version),
        })?;
    }
    Ok(())
}

fn stored_regions(diff: &Diff) -> Result<Vec<NewRegion>, AcquireError> {
    diff.regions
        .iter()
        .map(|region| {
            Ok(NewRegion {
                class: class_text(region)?,
                start: region.start,
                end: region.end,
                match_version: region.version,
                match_start: region.match_start,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dalsegno_store::fragments::FragmentRow;
    use dalsegno_store::known::NewKnownClip;
    use dalsegno_store::programs::NewProgram;
    use dalsegno_store::streams::NewStream;
    use std::sync::{Arc, Mutex};

    const PERIOD: usize = 30_000;
    const ROW_BINS: usize = 600;
    /// The audio of one row.
    const FRAGMENT_SECONDS: f64 = ROW_BINS as f64 / BIN_RATE;

    /// Smoothed noise, which matches only itself.
    fn noise(seed: u64, bins: usize) -> Vec<f32> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut level = 0.0_f32;
        (0..bins)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let value = (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
                level = 0.8 * level + 0.2 * value * 8.0;
                8.0 + level
            })
            .collect()
    }

    struct Fixture {
        database: SharedDatabase,
        row: StreamRow,
        program: i64,
        next_sq: u64,
        next_bin: u64,
    }

    impl Fixture {
        fn new() -> Self {
            let database = Database::open_in_memory().unwrap();
            let stream = NewStream {
                video_id: "abcDEF123_-".to_string(),
                title: "Example TV".to_string(),
                channel_id: None,
                channel_name: None,
                thumbnail_url: None,
                video_itag: Some(248),
                audio_itag: 140,
                fragment_len: 5.0,
                registered_at: 0,
            };
            let id = database.insert_stream(&stream).unwrap();
            let program = database
                .insert_program(&NewProgram {
                    short_name: "Example TV".to_string(),
                    channel_id: None,
                    name_template: "{name}".to_string(),
                    addition_suffix: "x".to_string(),
                    artist: None,
                    content_date: None,
                    description: None,
                    audio_language: None,
                    output_dir: "Example TV".to_string(),
                })
                .unwrap();
            database.link_stream_to_program(id, program).unwrap();
            Self {
                database: Arc::new(Mutex::new(database)),
                row: StreamRow { id, stream },
                program,
                next_sq: 1,
                next_bin: 0,
            }
        }

        fn store(&mut self, values: &[f32]) {
            let mut database = lock(&self.database).unwrap();
            let run = database
                .insert_feature_run(self.row.id, self.next_sq, 0.0)
                .unwrap();
            for chunk in values.chunks(ROW_BINS) {
                let row = EnvelopeRow {
                    sq: self.next_sq,
                    first_bin: self.next_bin,
                    values: chunk.to_vec(),
                };
                database.advance_feature_run(&run, &row).unwrap();
                self.next_sq += 1;
                self.next_bin += chunk.len() as u64;
            }
        }

        /// Records the audio fragments of everything stored so far.
        fn store_audio(&self) {
            let database = lock(&self.database).unwrap();
            for sq in 1..self.next_sq {
                let stream_time = (sq - 1) as f64 * FRAGMENT_SECONDS;
                database
                    .put_fragment(&FragmentRow {
                        stream_id: self.row.id,
                        itag: 140,
                        sq,
                        stream_time,
                        duration: FRAGMENT_SECONDS,
                        size: 1,
                        fetched_at: 0,
                    })
                    .unwrap();
            }
        }

        /// The stream time that each version's hold covers, oldest version first.
        fn held(&self) -> Vec<(f64, f64)> {
            let database = lock(&self.database).unwrap();
            let mut statement = database
                .connection()
                .prepare(
                    "SELECT sq_first, sq_last FROM retention_holds \
                     WHERE version_id IS NOT NULL AND expires_at IS NULL ORDER BY version_id",
                )
                .unwrap();
            statement
                .query_map([], |row| {
                    let (first, last): (i64, i64) = (row.get(0)?, row.get(1)?);
                    let start = |sq: i64| (sq - 1) as f64 * FRAGMENT_SECONDS;
                    Ok((start(first), start(last + 1)))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        }

        fn anchors(&self) -> Vec<(f64, f64)> {
            let database = lock(&self.database).unwrap();
            let mut statement = database
                .connection()
                .prepare("SELECT anchor_time, period_audio FROM versions ORDER BY id")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        }

        fn pass(&self) -> MonitorReport {
            run_pass(&self.database, &self.row, 1_000).unwrap()
        }

        fn count(&self, sql: &str) -> i64 {
            let database = lock(&self.database).unwrap();
            database
                .connection()
                .query_row(sql, [], |row| row.get(0))
                .unwrap()
        }
    }

    fn inserted(cycle: &[f32], seed: u64) -> Vec<f32> {
        [
            &cycle[..PERIOD / 2],
            &noise(seed, 5_000),
            &cycle[PERIOD / 2..],
        ]
        .concat()
    }

    #[test]
    fn a_stream_with_no_envelope_does_nothing() {
        assert_eq!(Fixture::new().pass(), MonitorReport::default());
    }

    #[test]
    fn the_first_period_records_the_first_version() {
        let mut fixture = Fixture::new();
        let cycle = noise(1, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());

        let report = fixture.pass();

        assert!((report.period.unwrap() - 3_000.0).abs() < 1.0, "{report:?}");
        assert_eq!(fixture.count("SELECT COUNT(*) FROM versions"), 1);
    }

    #[test]
    fn every_version_is_held_with_ten_minutes_either_side() {
        let mut fixture = Fixture::new();
        fixture.row.stream.fragment_len = FRAGMENT_SECONDS;
        let cycle = noise(28, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.store_audio();
        fixture.pass();
        assert_eq!(fixture.held().len(), 1, "the first version");
        let changed = inserted(&cycle, 29);
        fixture.store(&changed);
        fixture.store_audio();
        fixture.pass().opened.expect("a change");
        fixture.store(&[&changed[..], &changed].concat());
        fixture.store_audio();
        fixture.pass().confirmed.expect("a new version");

        let held = fixture.held();

        assert_eq!(held.len(), 2);
        for ((from, to), (anchor, period)) in held.into_iter().zip(fixture.anchors()) {
            let (before, after) = (anchor - from, to - anchor - period);
            assert!(
                (600.0..=600.0 + FRAGMENT_SECONDS).contains(&before),
                "{before} s before"
            );
            assert!(
                (600.0..=600.0 + FRAGMENT_SECONDS).contains(&after),
                "{after} s after"
            );
        }
    }

    #[test]
    fn audio_with_no_loop_records_how_far_it_could_see() {
        let mut fixture = Fixture::new();
        fixture.store(&noise(2, 30_000));

        assert_eq!(fixture.pass().period, None);
        assert_eq!(
            fixture.count("SELECT COUNT(*) FROM streams WHERE testable_period_max IS NOT NULL"),
            1
        );
    }

    #[test]
    fn an_unchanged_cycle_opens_nothing() {
        let mut fixture = Fixture::new();
        let cycle = noise(3, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        fixture.store(&cycle);

        assert_eq!(fixture.pass().opened, None);
        assert_eq!(fixture.count("SELECT COUNT(*) FROM changes"), 0);
    }

    #[test]
    fn a_change_opens_with_its_notification_and_closes_a_cycle_later() {
        let mut fixture = Fixture::new();
        let cycle = noise(4, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        let changed = inserted(&cycle, 5);
        fixture.store(&changed);

        let opened = fixture.pass().opened.expect("a change");

        assert_eq!(fixture.count("SELECT COUNT(*) FROM notifications"), 1);
        fixture.store(&[&changed[..], &changed].concat());
        let report = fixture.pass();
        assert_eq!(report.confirmed, Some(opened), "{report:?}");
        assert_eq!(fixture.count("SELECT COUNT(*) FROM notifications"), 2);
        assert_eq!(fixture.count("SELECT COUNT(*) FROM versions"), 2);
        assert_eq!(
            fixture.count("SELECT COUNT(*) FROM change_regions WHERE class = 'new'"),
            1
        );
        let new_start: f64 = lock(&fixture.database)
            .unwrap()
            .connection()
            .query_row(
                "SELECT start_time FROM change_regions WHERE class = 'new'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // In the latest cycle, two cycles after the insertion began 10,500 s in.
        assert!((new_start - 17_500.0).abs() < 60.0, "{new_start}");
        let database = lock(&fixture.database).unwrap();
        let current = database.current_version(fixture.program).unwrap().unwrap();
        assert!((current.period - 3_500.0).abs() < 1.0, "{current:?}");
        assert_eq!(database.open_change(fixture.program).unwrap(), None);
    }

    /// A cycle with a stretch that matches nothing, as a passing glitch of the origin.
    fn glitched(cycle: &[f32], seed: u64) -> Vec<f32> {
        [
            &cycle[..PERIOD / 2],
            &noise(seed, 3_000),
            &cycle[PERIOD / 2 + 3_000..],
        ]
        .concat()
    }

    /// Records an audio fragment for every envelope row stored so far, one a row.
    fn store_audio(fixture: &Fixture) {
        let seconds = ROW_BINS as f64 / BIN_RATE;
        let database = lock(&fixture.database).unwrap();
        for sq in 1..fixture.next_sq {
            database
                .put_fragment(&dalsegno_store::fragments::FragmentRow {
                    stream_id: fixture.row.id,
                    itag: fixture.row.stream.audio_itag,
                    sq,
                    stream_time: (sq - 1) as f64 * seconds,
                    duration: seconds,
                    size: 1,
                    fetched_at: 0,
                })
                .unwrap();
        }
    }

    fn prefetches(fixture: &Fixture) -> Vec<PrefetchTarget> {
        let database = lock(&fixture.database).unwrap();
        let mut statement = database
            .connection()
            .prepare("SELECT target FROM jobs WHERE kind = 'prefetch' ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|target| PrefetchTarget::parse(&target.unwrap()).unwrap())
            .collect()
    }

    #[test]
    fn a_confirmed_change_prefetches_each_new_region_where_it_first_aired() {
        let mut fixture = Fixture::new();
        let cycle = noise(14, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        let changed = inserted(&cycle, 15);
        fixture.store(&changed);
        store_audio(&fixture);
        fixture.pass().opened.expect("a change");
        fixture.store(&[&changed[..], &changed].concat());
        store_audio(&fixture);

        let confirmed = fixture.pass().confirmed.expect("a confirmation");

        let (start, end): (f64, f64) = lock(&fixture.database)
            .unwrap()
            .connection()
            .query_row(
                "SELECT start_time, end_time FROM change_regions WHERE class = 'new'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let seconds = ROW_BINS as f64 / BIN_RATE;
        let sq_at = |time: f64| (time / seconds).floor() as u64 + 1;
        let targets = prefetches(&fixture);
        assert_eq!(targets.len(), 2, "{targets:?}");
        let region = &targets[1];
        assert_eq!(region.change, confirmed);
        assert_eq!(region.first, sq_at(start - CANDIDATE_MARGIN_SECONDS));
        assert_eq!(region.last, sq_at(end + CANDIDATE_MARGIN_SECONDS));
    }

    /// Has `video` play in a first version, leave it, and come back. Returns the change that
    /// brings it back.
    fn bring_back(fixture: &mut Fixture, cycle: &[f32], video: &[f32]) -> i64 {
        let with_video = |at: usize| [&cycle[..at], video, &cycle[at..]].concat();
        let versions = [
            with_video(PERIOD / 2),
            cycle.to_vec(),
            with_video(PERIOD / 3),
        ];
        fixture.store(&versions[0].repeat(3));
        store_audio(fixture);
        fixture.pass();
        let mut confirmed = 0;
        for version in &versions[1..] {
            fixture.store(version);
            store_audio(fixture);
            fixture.pass().opened.expect("a change");
            fixture.store(&version.repeat(2));
            store_audio(fixture);
            confirmed = fixture.pass().confirmed.expect("a confirmation");
        }
        confirmed
    }

    /// The added regions of a change: class, matched version and length.
    fn added_regions(fixture: &Fixture, change: i64) -> Vec<(String, Option<i64>, f64)> {
        let database = lock(&fixture.database).unwrap();
        let mut statement = database
            .connection()
            .prepare(
                "SELECT class, match_version_id, end_time - start_time FROM change_regions \
                 WHERE change_id = ?1 AND class IN ('new', 'revival', 'known')",
            )
            .unwrap();
        statement
            .query_map([change], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_video_of_an_older_version_is_a_revival_and_is_prefetched() {
        let mut fixture = Fixture::new();
        let video = noise(31, 5_000);

        let change = bring_back(&mut fixture, &noise(30, PERIOD), &video);

        let added = added_regions(&fixture, change);
        assert_eq!(added.len(), 1, "{added:?}");
        let (class, version, seconds) = &added[0];
        assert_eq!((class.as_str(), *version), ("revival", Some(1)));
        assert!((seconds - 500.0).abs() < 10.0, "{seconds}");
        let targets = prefetches(&fixture);
        let of_change = targets.iter().filter(|target| target.change == change);
        assert_eq!(of_change.count(), 2, "at the signal and at the region");
    }

    #[test]
    fn a_registered_clip_is_known_when_it_comes_back() {
        let mut fixture = Fixture::new();
        let video = noise(33, 5_000);
        lock(&fixture.database)
            .unwrap()
            .insert_known_clip(
                fixture.program,
                &NewKnownClip {
                    name: "jingle",
                    duration: 500.0,
                    feature: ENVELOPE_FEATURE,
                    values: &video,
                },
            )
            .unwrap();

        let change = bring_back(&mut fixture, &noise(32, PERIOD), &video);

        let classes: Vec<String> = added_regions(&fixture, change)
            .into_iter()
            .map(|(class, ..)| class)
            .collect();
        assert_eq!(classes, ["known"]);
    }

    #[test]
    fn a_change_whose_next_cycle_is_the_old_version_is_dismissed() {
        let mut fixture = Fixture::new();
        let cycle = noise(12, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        fixture.store(&glitched(&cycle, 13));
        let opened = fixture.pass().opened.expect("a change");
        fixture.store(&[&cycle[..], &cycle].concat());

        let report = fixture.pass();

        assert_eq!(
            (report.confirmed, report.dismissed),
            (None, Some(opened)),
            "{report:?}"
        );
        assert_eq!(
            fixture.count("SELECT COUNT(*) FROM changes WHERE state = 'dismissed'"),
            1
        );
        assert_eq!(fixture.count("SELECT COUNT(*) FROM versions"), 1);
        assert_eq!(
            fixture.count(
                "SELECT COUNT(*) FROM notifications WHERE subject LIKE 'change:%:dismissed'"
            ),
            1
        );
    }

    /// Bins of a cycle longer than the three hours that period estimation looks back, so that
    /// after a slip it can see the short cycle alone.
    const LONG_PERIOD: usize = 120_000;
    /// Bins that playback leaves out.
    const SKIPPED: usize = 442;
    /// Where in the cycle it leaves them out, and where the pass after that ends.
    const SKIP: usize = LONG_PERIOD / 2;
    const SEEN: usize = SKIP + 20_000;

    /// A stream whose playback left out the same seconds in two cycles. Returns it with its cycle
    /// and the change that this opened.
    fn skipped_twice(seed: u64) -> (Fixture, Vec<f32>, i64) {
        let mut fixture = Fixture::new();
        let cycle = noise(seed, LONG_PERIOD);
        fixture.store(&[&cycle[..], &cycle].concat());
        fixture.pass();
        fixture.store(&[&cycle[..SKIP], &cycle[SKIP + SKIPPED..SEEN]].concat());
        assert_eq!(fixture.pass().opened, None, "it can still be a skip");
        fixture.store(&[&cycle[SEEN..], &cycle[..SKIP], &cycle[SKIP + SKIPPED..SEEN]].concat());
        let opened = fixture.pass().opened.expect("a change");
        (fixture, cycle, opened)
    }

    #[test]
    fn a_skip_of_playback_opens_no_change() {
        let mut fixture = Fixture::new();
        let cycle = noise(24, LONG_PERIOD);
        fixture.store(&[&cycle[..], &cycle].concat());
        fixture.pass();
        fixture.store(&[&cycle[..SKIP], &cycle[SKIP + SKIPPED..SEEN]].concat());
        assert_eq!(fixture.pass().opened, None);
        fixture.store(&[&cycle[SEEN..], &cycle[..SEEN]].concat());
        assert_eq!(fixture.pass().opened, None, "where the audio returns");
        fixture.store(&[&cycle[SEEN..], &cycle[..SEEN]].concat());
        assert_eq!(fixture.pass().opened, None);

        assert_eq!(fixture.count("SELECT COUNT(*) FROM changes"), 0);
        assert_eq!(fixture.count("SELECT COUNT(*) FROM notifications"), 0);
    }

    #[test]
    fn a_short_removal_is_dated_from_where_it_was_first_left_out() {
        let (fixture, _, opened) = skipped_twice(26);

        let start: f64 = lock(&fixture.database)
            .unwrap()
            .connection()
            .query_row(
                "SELECT start_time FROM changes WHERE id = ?1",
                [opened],
                |row| row.get(0),
            )
            .unwrap();

        let left_out = (2 * LONG_PERIOD + SKIP) as f64 / BIN_RATE;
        assert!((start - left_out).abs() <= 60.0, "{start} and {left_out}");
    }

    #[test]
    fn a_failed_check_leaves_a_change_open_until_the_old_version_is_back() {
        let (mut fixture, cycle, opened) = skipped_twice(20);

        let short = fixture.pass();

        assert_eq!((short.confirmed, short.dismissed), (None, None));
        assert_eq!(fixture.count("SELECT COUNT(*) FROM versions"), 1);
        assert_eq!(fixture.count("SELECT COUNT(*) FROM notifications"), 1);
        fixture.store(&cycle[SEEN..]);
        assert_eq!(fixture.pass().dismissed, None, "less than a cycle later");
        fixture.store(&[&cycle[..], &cycle[..SEEN]].concat());

        let back = fixture.pass();

        assert_eq!(
            (back.confirmed, back.dismissed),
            (None, Some(opened)),
            "{back:?}"
        );
    }

    #[test]
    fn a_failed_check_does_not_hold_a_change_past_the_time_to_export_it() {
        let (fixture, _, opened) = skipped_twice(21);
        lock(&fixture.database)
            .unwrap()
            .connection()
            .execute(
                "UPDATE changes SET dvr_deadline_at = ?1",
                [1_000 + LAST_CHANCE_MS],
            )
            .unwrap();

        assert_eq!(fixture.pass().confirmed, Some(opened));
    }

    #[test]
    fn a_dismissal_corrects_a_period_that_was_measured_across_a_skip() {
        let mut fixture = Fixture::new();
        let cycle = noise(22, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        let set = |fixture: &Fixture, seconds: f64| {
            let database = lock(&fixture.database).unwrap();
            database.set_stream_period(fixture.row.id, seconds).unwrap();
        };
        fixture.store(&glitched(&cycle, 23));
        fixture.pass().opened.expect("a change");
        set(&fixture, 2_998.0);
        fixture.store(&[&cycle[..], &cycle].concat());
        assert!(fixture.pass().dismissed.is_some());

        fixture.store(&cycle);
        let after = fixture.pass();

        assert_eq!(after.opened, None);
        assert!((after.period.unwrap() - 3_000.0).abs() < 0.2, "{after:?}");
        assert_eq!(fixture.count("SELECT COUNT(*) FROM versions"), 1);
    }

    #[test]
    fn a_version_measured_across_a_skip_is_compared_at_the_period_that_tracking_follows() {
        let mut fixture = Fixture::new();
        let mut cycle = noise(25, PERIOD);
        // The compared cycle ends in flat audio that is too weak to be found by searching.
        for value in &mut cycle[PERIOD - 1_600..] {
            *value = 8.0 + (*value - 8.0) * 0.25;
        }
        let mut weak = cycle.clone();
        let added = noise(27, 1_600);
        for (value, other) in weak[PERIOD - 1_600..].iter_mut().zip(&added) {
            *value += (other - 8.0) * 0.27;
        }
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        lock(&fixture.database)
            .unwrap()
            .connection()
            .execute("UPDATE versions SET period_audio = 2998.0", [])
            .unwrap();
        fixture.store(&glitched(&cycle, 26));
        let opened = fixture.pass().opened.expect("a change");
        fixture.store(&[&cycle[..], &weak].concat());

        let closed = fixture.pass();

        assert_eq!(closed.dismissed, Some(opened), "{closed:?}");
    }

    #[test]
    fn a_recorded_period_gives_way_only_to_one_close_by() {
        assert_eq!(corrected_period(2_998.0, 3_000.0), 3_000.0);
        assert_eq!(corrected_period(2_900.0, 3_000.0), 2_900.0);
    }

    #[test]
    fn a_slip_of_a_few_seconds_and_its_return_open_nothing() {
        let mut fixture = Fixture::new();
        let cycle = noise(24, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();

        fixture.store(&[&cycle[..PERIOD / 2], &cycle[PERIOD / 2 + 41..]].concat());
        let slipped = fixture.pass();
        fixture.store(&[&cycle[..], &cycle].concat());
        let back = fixture.pass();

        assert_eq!((slipped.opened, back.opened), (None, None));
        assert!(
            (slipped.period.unwrap() - 2_995.9).abs() < 0.2,
            "{slipped:?}"
        );
        assert!((back.period.unwrap() - 3_000.0).abs() < 0.2, "{back:?}");
        assert_eq!(fixture.count("SELECT COUNT(*) FROM notifications"), 0);
    }

    #[test]
    fn a_later_pass_leaves_a_confirmed_change_alone() {
        let mut fixture = Fixture::new();
        let cycle = noise(6, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        let changed = inserted(&cycle, 7);
        fixture.store(&changed);
        fixture.pass();
        fixture.store(&[&changed[..], &changed].concat());
        assert!(fixture.pass().confirmed.is_some());
        fixture.store(&changed);

        let report = fixture.pass();

        assert_eq!((report.opened, report.confirmed), (None, None));
        assert_eq!(fixture.count("SELECT COUNT(*) FROM changes"), 1);
    }

    #[test]
    fn a_stream_with_no_program_gets_one_and_its_change_is_seen() {
        let mut fixture = Fixture::new();
        lock(&fixture.database)
            .unwrap()
            .connection()
            .execute("UPDATE streams SET program_id = NULL", [])
            .unwrap();
        let cycle = noise(8, PERIOD);
        fixture.store(&[&cycle[..], &cycle, &cycle].concat());
        fixture.pass();
        fixture.store(&inserted(&cycle, 9));

        assert!(fixture.pass().opened.is_some());
        assert_eq!(fixture.count("SELECT COUNT(*) FROM programs"), 2);
    }

    #[test]
    fn a_gap_in_the_envelope_is_marked_invalid() {
        let mut fixture = Fixture::new();
        fixture.store(&noise(10, 1_000));
        fixture.next_bin += 500;
        fixture.next_sq += 1;
        fixture.store(&noise(11, 1_000));

        let database = lock(&fixture.database).unwrap();
        let series = read_history(&database, fixture.row.id).unwrap().unwrap();

        assert_eq!(series.values.len(), 2_500);
        assert!(!series.valid[1_200]);
        assert!(series.valid[1_600]);
    }
}
