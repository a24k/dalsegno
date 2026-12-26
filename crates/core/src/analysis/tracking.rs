//! Following the lag over time, and turning it into change signals (D-01, D-04, D-05).

use super::diff::stretches_that_differ;
use super::ncc::{Correlator, MIN_REFERENCE_DEVIATION, Match, search};
use super::same_audio::is_same_audio;
use super::series::Prepared;
use super::videos::split_at_silences;
use rayon::prelude::*;
use serde::Serialize;
use std::ops::Range;

const THREE_HOURS: f64 = 3.0 * 3600.0;

/// Tracking parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackConfig {
    /// Seconds between points. 30 s keeps a 3:31 song from slipping between points (D-04).
    pub step: f64,
    /// Window, in seconds.
    pub window: f64,
    /// Score that counts as a match. The measured range is 0.6 to 0.7.
    pub threshold: f32,
    /// Lags within this many seconds belong to one run.
    pub lag_tolerance: f64,
    /// A run of at most this many points with other lags on both sides is an outlier.
    pub outlier_points: usize,
    /// A lag run must last this long to count as a shift, in seconds.
    pub min_shift_seconds: f64,
    /// A shift of at most this much is a slip of playback and no change, in seconds. New audio
    /// that takes the place of old audio of about the same length is unmatched, and still signals.
    pub slip_tolerance: f64,
    /// A lag that is shorter by at most this much can be a skip of playback, in seconds. It
    /// signals once it has outlasted a cycle, which a skip never does.
    pub max_skip_seconds: f64,
    /// Audio around a skip that never played before is shorter than this, in seconds. It allows
    /// for how coarsely the place is found.
    pub max_unknown_seconds: f64,
    /// Points in a stretch before it can signal new content (D-04).
    pub min_unmatched_points: usize,
    /// Audio that differs for less than this between two runs at one lag is no change, in seconds.
    pub min_replaced_seconds: f64,
    /// A lag held for this many points can vouch for the audio around it. This must outlast
    /// repeated material, which matches its other occurrences for as long as it plays.
    pub min_lasting_points: usize,
    /// Seconds without a stable run that count as lost track (D-01).
    pub lost_track_seconds: f64,
}

impl Default for TrackConfig {
    fn default() -> Self {
        Self {
            step: 30.0,
            window: 60.0,
            threshold: 0.65,
            lag_tolerance: 1.0,
            outlier_points: 3,
            min_shift_seconds: 600.0,
            slip_tolerance: 5.0,
            max_skip_seconds: 90.0,
            max_unknown_seconds: 15.0,
            min_unmatched_points: 4,
            min_replaced_seconds: 30.0,
            min_lasting_points: 10,
            lost_track_seconds: 1800.0,
        }
    }
}

/// The result at one time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackPoint {
    /// Stream time of the window's start.
    pub time: f64,
    /// What the search found.
    pub found: Match,
}

/// What a stretch of points means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunKind {
    /// A steady lag.
    Lag,
    /// A short run between other lags, usually repeated material.
    Outlier,
    /// Audible content that matched nothing.
    Unmatched,
    /// Silence or a recording gap, which is no evidence.
    NoData,
}

/// A stretch of consecutive points that mean the same thing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LagRun {
    /// Stream time of the first point.
    pub start: f64,
    /// Stream time of the last point.
    pub end: f64,
    /// What the stretch is.
    pub kind: RunKind,
    /// The lag, for `Lag` and `Outlier`.
    pub lag: Option<f64>,
    /// Points in the stretch.
    pub points: usize,
}

/// A reason to think the playlist changed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// The lag settled at the period plus `delta`.
    LagShift {
        /// When the new lag began.
        start: f64,
        /// When it was last seen.
        end: f64,
        /// Net change in seconds.
        delta: f64,
    },
    /// Audible content matched nothing, including a net-zero replacement.
    Unmatched {
        /// First point.
        start: f64,
        /// Last point.
        end: f64,
    },
    /// No stable run for a long time, so the search should widen.
    LostTrack {
        /// When stability ended.
        start: f64,
        /// When it returned, or the end of the data.
        end: f64,
    },
}

/// Returns the normal lag search range for a period (D-01).
pub fn lag_bounds(period: f64) -> Range<f64> {
    (period / 2.0).max(period - THREE_HOURS)..(1.5 * period).min(period + THREE_HOURS)
}

/// Tracks each step in `times`. `widened` searches every lag the history allows (D-01).
pub fn track(
    data: &Prepared,
    period: f64,
    times: Range<f64>,
    config: &TrackConfig,
    widened: bool,
) -> Vec<TrackPoint> {
    let count = ((times.end - times.start) / config.step).ceil().max(0.0) as usize;
    let lags = if widened {
        config.window..data.end_time() - data.start_time
    } else {
        lag_bounds(period)
    };
    (0..count)
        .into_par_iter()
        .map_init(Correlator::default, |correlator, index| {
            let time = times.start + index as f64 * config.step;
            TrackPoint {
                time,
                found: search(
                    correlator,
                    data,
                    time,
                    config.window,
                    lags.clone(),
                    config.threshold,
                    Some(period),
                ),
            }
        })
        .collect()
}

/// Groups points into runs, and marks isolated short runs as outliers.
pub fn summarise(points: &[TrackPoint], config: &TrackConfig) -> Vec<LagRun> {
    let mut runs: Vec<LagRun> = Vec::new();
    for point in points {
        let (kind, lag) = match point.found {
            Match::NoData => (RunKind::NoData, None),
            Match::NoMatch => (RunKind::Unmatched, None),
            Match::Lag { lag, .. } => (RunKind::Lag, Some(lag)),
        };
        match runs.last_mut() {
            Some(run) if continues(run, kind, lag, config) => {
                run.end = point.time;
                run.points += 1;
            }
            _ => runs.push(LagRun {
                start: point.time,
                end: point.time,
                kind,
                lag,
                points: 1,
            }),
        }
    }
    mark_outliers(&runs, config)
}

fn continues(run: &LagRun, kind: RunKind, lag: Option<f64>, config: &TrackConfig) -> bool {
    let same_lag = match (run.lag, lag) {
        (Some(a), Some(b)) => (a - b).abs() <= config.lag_tolerance,
        (None, None) => true,
        _ => false,
    };
    run.kind == kind && same_lag
}

fn mark_outliers(runs: &[LagRun], config: &TrackConfig) -> Vec<LagRun> {
    let differs = |run: &LagRun, other: Option<&LagRun>| {
        other.is_none_or(|neighbour| {
            neighbour.kind != RunKind::Lag || !continues(neighbour, run.kind, run.lag, config)
        })
    };
    runs.iter()
        .enumerate()
        .map(|(index, run)| {
            let previous = index.checked_sub(1).and_then(|at| runs.get(at));
            let is_short = run.kind == RunKind::Lag && run.points <= config.outlier_points;
            if is_short && differs(run, previous) && differs(run, runs.get(index + 1)) {
                LagRun {
                    kind: RunKind::Outlier,
                    ..*run
                }
            } else {
                *run
            }
        })
        .collect()
}

/// Turns runs into signals. A score drop alone never fires (FR-N4).
pub fn detect_signals(
    data: &Prepared,
    runs: &[LagRun],
    period: f64,
    config: &TrackConfig,
) -> Vec<Signal> {
    let own = own_lag(runs, period, config);
    let mut signals = Vec::new();
    let mut stable_until: Option<f64> = runs.first().map(|run| run.start);
    for run in runs {
        match (run.kind, run.lag) {
            (RunKind::Lag, Some(lag)) => {
                if stable_until.is_some_and(|since| run.start - since >= config.lost_track_seconds)
                {
                    signals.push(Signal::LostTrack {
                        start: stable_until.unwrap_or(run.start),
                        end: run.start,
                    });
                }
                stable_until = Some(run.end);
                let delta = lag - period;
                let lasted = run.end - run.start >= config.min_shift_seconds;
                if lasted && delta.abs() > config.slip_tolerance {
                    let start = match shortening(data, run, own, config) {
                        Shortening::Undecided => None,
                        Shortening::Held { since } => Some(since),
                        Shortening::Other => Some(run.start),
                    };
                    signals.extend(start.map(|start| Signal::LagShift {
                        start,
                        end: run.end,
                        delta,
                    }));
                }
            }
            // Silence and outages are no evidence, so they do not count towards lost track.
            (RunKind::NoData, _) => {
                let skipped = run.end - run.start + config.step;
                stable_until = stable_until.map(|since| since + skipped);
            }
            _ => {}
        }
    }
    if let (Some(since), Some(last)) = (stable_until, runs.last())
        && last.end - since >= config.lost_track_seconds
    {
        signals.push(Signal::LostTrack {
            start: since,
            end: last.end,
        });
    }
    signals.extend(
        unmatched_signals(data, runs, config)
            .into_iter()
            .filter(|signal| !plays_at(data, signal, own, config))
            .filter(|signal| !returns_from_skip(data, signal, runs, own, config)),
    );
    signals
}

/// What a lag that is a little shorter than the period's own means.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shortening {
    /// Playback skipped, or a short video was removed. Until the place comes round again, the
    /// audio is the same for both.
    Undecided,
    /// The place came round again and the lag held, so a video was removed.
    Held {
        /// When it was first left out.
        since: f64,
    },
    /// Anything else, such as a lag that is far shorter, or new audio where it began.
    Other,
}

/// Judges a lag that settled away from `own`.
///
/// A skip leaves out some seconds once. The next cycle plays them again, and the lag returns.
fn shortening(data: &Prepared, run: &LagRun, own: f64, config: &TrackConfig) -> Shortening {
    let Some(lag) = run.lag.filter(|lag| can_be_skip(*lag, own, config)) else {
        return Shortening::Other;
    };
    let Some((before, after)) = where_lag_moved(data, run.start, own, lag, config) else {
        return Shortening::Other;
    };
    if !plays_at_either(data, before..after + config.window, (own, lag), config) {
        return Shortening::Other;
    }
    // One window over the place matches at neither lag, and one more shows which it is.
    if run.end >= after + lag + 2.0 * config.window {
        Shortening::Held { since: after }
    } else {
        Shortening::Undecided
    }
}

fn can_be_skip(lag: f64, own: f64, config: &TrackConfig) -> bool {
    let left_out = own - lag;
    left_out > config.slip_tolerance && left_out <= config.max_skip_seconds
}

/// Goes back from `from`, where audio plays at `new`, to where it last played at `old`. Returns
/// the last window at the old lag and the first one at the new lag.
fn where_lag_moved(
    data: &Prepared,
    from: f64,
    old: f64,
    new: f64,
    config: &TrackConfig,
) -> Option<(f64, f64)> {
    let mut correlator = Correlator::default();
    let mut score =
        |time: f64, lag: f64| correlation_at(&mut correlator, data, time, lag, config.window);
    let mut after = from;
    let mut time = from;
    let mut before = None;
    let mut agreeing = 0;
    while time > data.time_of(0) + old {
        time -= config.step;
        let (Some(at_old), Some(at_new)) = (score(time, old), score(time, new)) else {
            continue;
        };
        // Repeated material can match at both, and says nothing.
        if at_new >= config.threshold {
            (after, before, agreeing) = (time, None, 0);
        } else if at_old >= config.threshold {
            agreeing += 1;
            let last = *before.get_or_insert(time);
            // Flat music matches at the wrong lag by chance, though not for long.
            if agreeing == config.min_unmatched_points {
                return Some((last, after));
            }
        }
    }
    None
}

/// Whether everything in `range` is what played at one of two lags.
///
/// Whole windows would hide new audio that is shorter than they are, so each second is compared.
fn plays_at_either(
    data: &Prepared,
    range: Range<f64>,
    (first, second): (f64, f64),
    config: &TrackConfig,
) -> bool {
    // Audio is known by what surrounds it, so more is compared than is asked about.
    let around = 2.0 * config.window;
    let from = (range.start - around).max(data.time_of(0) + first.max(second) + 1.0);
    let range = from.min(range.start)..(range.end + around).min(data.end_time());
    let mut correlator = Correlator::default();
    let mut differing = |lag: f64, near: f64| {
        let lag = lag_near(&mut correlator, data, near, lag, config);
        let gain = level_gain(data, near, lag, config).unwrap_or(0.0);
        stretches_that_differ(data, range.clone(), lag, &[gain])
    };
    let (at_first, at_second) = (
        differing(first, range.start),
        differing(second, range.end - config.window),
    );
    at_first.iter().all(|(from, to)| {
        at_second
            .iter()
            .all(|(other, until)| to.min(*until) - from.max(*other) < config.max_unknown_seconds)
    })
}

/// Measures `lag` again at one window. It drifts by some tenths of a second over a cycle, which
/// is too much for comparing single seconds.
fn lag_near(
    correlator: &mut Correlator,
    data: &Prepared,
    time: f64,
    lag: f64,
    config: &TrackConfig,
) -> f64 {
    const STEPS: i32 = 10;
    (-STEPS..=STEPS)
        .map(|step| lag + f64::from(step) / data.rate)
        .filter_map(|near| {
            let score = correlation_at(correlator, data, time, near, config.window)?;
            (score >= config.threshold).then_some((near, score))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(lag, |(near, _)| near)
}

/// How much louder a window is than what played `lag` seconds earlier.
fn level_gain(data: &Prepared, time: f64, lag: f64, config: &TrackConfig) -> Option<f64> {
    Some(data.mean(time, config.window)? - data.mean(time - lag, config.window)?)
}

/// Whether an unmatched signal is the audio that the cycle before skipped.
///
/// It last played two cycles earlier, and what follows it plays at the period's own lag again.
fn returns_from_skip(
    data: &Prepared,
    signal: &Signal,
    runs: &[LagRun],
    own: f64,
    config: &TrackConfig,
) -> bool {
    let Signal::Unmatched { start, end } = *signal else {
        return false;
    };
    runs.iter()
        .filter(|run| run.kind == RunKind::Lag && run.start <= start)
        .filter_map(|run| run.lag)
        .filter(|lag| can_be_skip(*lag, own, config))
        .any(|lag| plays_at_either(data, start..end + config.window, (own + lag, own), config))
}

/// The lag of the longest run at the period, give or take a slip.
fn own_lag(runs: &[LagRun], period: f64, config: &TrackConfig) -> f64 {
    runs.iter()
        .filter_map(|run| Some((run.points, run.lag?)))
        .filter(|(_, lag)| (lag - period).abs() <= config.slip_tolerance)
        .max_by_key(|(points, _)| *points)
        .map_or(period, |(_, lag)| lag)
}

/// Whether the audio of an unmatched signal is what played `lag` seconds earlier.
///
/// A pass begins and ends anywhere. Where that leaves too few points for the period's own lag to
/// last, repeated material nearby can last longer, and its lag says nothing about other audio.
fn plays_at(data: &Prepared, signal: &Signal, lag: f64, config: &TrackConfig) -> bool {
    let Signal::Unmatched { start, end } = *signal else {
        return false;
    };
    is_same_audio(data, start, data, start - lag, end - start + config.step) == Some(true)
}

/// Finds content that differs from the cycle before.
///
/// A window of flat music often matches somewhere by chance, and matches poorly where it should,
/// so single points say little. Instead, everything after a lasting lag is judged as a whole at
/// that lag, up to where the same lag lasts again.
fn unmatched_signals(data: &Prepared, runs: &[LagRun], config: &TrackConfig) -> Vec<Signal> {
    let lasting =
        |run: &LagRun| run.kind == RunKind::Lag && run.points >= config.min_lasting_points;
    let same_lag = |a: &LagRun, b: &LagRun| {
        a.lag
            .zip(b.lag)
            .is_some_and(|(x, y)| (x - y).abs() <= config.lag_tolerance)
    };
    let mut signals = Vec::new();
    let first = runs.iter().position(lasting).unwrap_or(runs.len());
    signals.extend(raw_signals(&runs[..first], config));
    let mut at = first;
    while at < runs.len() {
        let anchor = runs[at];
        // A lag that settles elsewhere is a real change, and repeated material only visits.
        let settled = |run: &LagRun| run.end - run.start >= config.min_shift_seconds;
        let again = (at + 1..runs.len())
            .find(|index| {
                let run = &runs[*index];
                lasting(run) && (same_lag(run, &anchor) || settled(run))
            })
            .filter(|index| same_lag(&runs[*index], &anchor));
        let next = (at + 1..runs.len()).find(|index| lasting(&runs[*index]));
        match (again, next) {
            (Some(end), _) => {
                signals.extend(replaced_signals(data, &anchor, &runs[end], config));
                at = end;
            }
            (None, Some(end)) if is_slip(&runs[end], &anchor, config) => {
                let gap = &runs[at + 1..end];
                signals.extend(slip_signals(data, gap, &anchor, &runs[end], config));
                at = end;
            }
            // The lag moved on, so the audio before the new lag was never in the old cycle.
            (None, Some(end)) => {
                signals.extend(raw_signals(&runs[at + 1..end], config));
                at = end;
            }
            (None, None) => {
                signals.extend(judged_signals(data, &runs[at + 1..], &anchor, config));
                at = runs.len();
            }
        }
    }
    signals
}

/// Whether two lags are apart by no more than a slip of playback.
fn is_slip(a: &LagRun, b: &LagRun, config: &TrackConfig) -> bool {
    a.lag
        .zip(b.lag)
        .is_some_and(|(x, y)| (x - y).abs() <= config.slip_tolerance)
}

/// Judges each part of `runs` between stretches of no data, at the lag of `anchor`.
fn judged_signals(
    data: &Prepared,
    runs: &[LagRun],
    anchor: &LagRun,
    config: &TrackConfig,
) -> Vec<Signal> {
    let Some(lag) = anchor.lag else {
        return Vec::new();
    };
    runs.split(|run| run.kind == RunKind::NoData)
        .flat_map(|part| {
            let (Some(first), Some(last)) = (part.first(), part.last()) else {
                return Vec::new();
            };
            if part.iter().map(|run| run.points).sum::<usize>() < config.min_unmatched_points {
                return Vec::new();
            }
            let seconds = last.end - first.start + config.step;
            match is_same_audio(data, first.start, data, first.start - lag, seconds) {
                Some(true) => Vec::new(),
                Some(false) => differing_videos(data, first.start..last.end, seconds, lag, config),
                None => raw_signals(part, config),
            }
        })
        .collect()
}

/// Signals audio that was replaced between two runs at one lag.
///
/// The lag holds on both sides, so the audio between is known to belong there, and each second of
/// it can be compared. That sees changes far shorter than a window.
fn replaced_signals(
    data: &Prepared,
    before: &LagRun,
    after: &LagRun,
    config: &TrackConfig,
) -> Vec<Signal> {
    let Some(lag) = after.lag else {
        return Vec::new();
    };
    // The volume can change at any time, and is no reason to signal.
    let gains =
        [before.end, after.start].map(|time| level_gain(data, time, lag, config).unwrap_or(0.0));
    // The windows on either side match, but can hold some of the change. One more on each side
    // gives the audio there enough to be known by.
    let range = before.end - config.window..after.start + 2.0 * config.window;
    stretches_that_differ(data, range, lag, &gains)
        .into_iter()
        .filter(|(start, end)| end - start >= config.min_replaced_seconds)
        // A signal ends at its last point, which is the start of a window.
        .map(|(start, end)| Signal::Unmatched {
            start,
            end: (end - config.window).max(start),
        })
        .collect()
}

/// Judges `runs` between two lags that are a slip apart.
///
/// Playback slipped, or a video made way for one of nearly the same length. After a slip, the
/// audio plays at the old lag up to some moment and at the new lag from there.
fn slip_signals(
    data: &Prepared,
    runs: &[LagRun],
    before: &LagRun,
    after: &LagRun,
    config: &TrackConfig,
) -> Vec<Signal> {
    let (Some(old), Some(new)) = (before.lag, after.lag) else {
        return Vec::new();
    };
    // A window over the slip itself matches at neither lag, so more points than that must fail.
    // The moved lag is evidence too, so this is fewer than new audio needs at a steady lag.
    let slip_points = (config.window / config.step).ceil() as usize;
    let plays = |from: f64, to: f64, lag: f64| {
        to <= from || is_same_audio(data, from, data, from - lag, to - from) == Some(true)
    };
    runs.split(|run| run.kind == RunKind::NoData)
        .flat_map(|part| {
            let (Some(first), Some(last)) = (part.first(), part.last()) else {
                return Vec::new();
            };
            let points = part.iter().map(|run| run.points).sum::<usize>();
            let end = last.end + config.step;
            let slipped = (0..=points)
                .map(|point| (first.start + point as f64 * config.step).min(end))
                .any(|moment| plays(first.start, moment, old) && plays(moment, end, new));
            if points <= slip_points || slipped {
                return Vec::new();
            }
            differing_videos(data, first.start..last.end, end - first.start, old, config)
                .into_iter()
                .filter(|signal| !plays_at(data, signal, new, config))
                .collect()
        })
        .collect()
}

/// Signals the videos of a differing stretch that differ, or all of it when none stands out.
fn differing_videos(
    data: &Prepared,
    points: Range<f64>,
    seconds: f64,
    lag: f64,
    config: &TrackConfig,
) -> Vec<Signal> {
    let pieces = split_at_silences(data, points.start, points.start + seconds);
    let differing = pieces.iter().filter(|(start, end)| {
        is_same_audio(data, *start, data, *start - lag, end - start) != Some(true)
    });
    let mut stretches: Vec<(f64, f64)> = Vec::new();
    for (start, end) in differing {
        match stretches.last_mut() {
            Some(last) if last.1 == *start => last.1 = *end,
            _ => stretches.push((*start, *end)),
        }
    }
    let whole_end = points.start + seconds;
    if stretches.is_empty() {
        stretches.push((points.start, whole_end));
    }
    // A signal ends at its last point, which is the start of a window.
    stretches
        .iter()
        .map(|(start, end)| Signal::Unmatched {
            start: *start,
            end: if *end == whole_end {
                points.end
            } else {
                (end - config.window).max(*start)
            },
        })
        .collect()
}

/// Signals every long unmatched run, for audio with no lag to judge it by.
fn raw_signals(runs: &[LagRun], config: &TrackConfig) -> Vec<Signal> {
    runs.iter()
        .filter(|run| run.kind == RunKind::Unmatched && run.points >= config.min_unmatched_points)
        .map(|run| Signal::Unmatched {
            start: run.start,
            end: run.end,
        })
        .collect()
}

/// Where a change begins and ends, within the window size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChangeBounds {
    /// When the old period stopped matching.
    pub start: Option<f64>,
    /// When the new period started matching for good.
    pub end: Option<f64>,
}

/// Compares the old and new period at 5-second steps over `times` (±30–60 s).
pub fn narrow_change(
    data: &Prepared,
    times: Range<f64>,
    old_period: f64,
    new_period: f64,
    config: &TrackConfig,
) -> ChangeBounds {
    const STEP: f64 = 5.0;
    let count = ((times.end - times.start) / STEP).ceil().max(0.0) as usize;
    let moments = (0..count).map(|index| times.start + index as f64 * STEP);
    let mut correlator = Correlator::default();
    let mut breaks = |time: &f64, period: f64| {
        correlation_at(&mut correlator, data, *time, period, config.window)
            .is_some_and(|score| score < config.threshold)
    };
    let start = moments.clone().find(|time| breaks(time, old_period));
    let end = moments
        .rev()
        .find(|time| breaks(time, new_period))
        .map(|time| time + STEP);
    ChangeBounds { start, end }
}

fn correlation_at(
    correlator: &mut Correlator,
    data: &Prepared,
    time: f64,
    lag: f64,
    window: f64,
) -> Option<f32> {
    let length = data.samples(window);
    let start = data.index_of(time)?;
    let earlier = start.checked_sub(data.samples(lag))?;
    if start + length > data.len() || data.stats(start, length).1 < MIN_REFERENCE_DEVIATION {
        return None;
    }
    if !data.has_data(start, length) || !data.has_data(earlier, length) {
        return None;
    }
    correlator
        .scores(data, start..start + length, earlier..earlier + 1)
        .first()
        .copied()
}

#[cfg(test)]
mod tests;
