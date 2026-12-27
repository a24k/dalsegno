//! Running the analysis on a case, the way a pass of the service does, and judging the result.

use crate::audio::{Generator, RATE, recorded, seconds};
use crate::cases::{Added, Case, Origin, Stretch};
use dalsegno_core::analysis::{
    Diff, DiffConfig, PeriodConfig, PeriodEstimate, Prepared, Region, RegionClass, Series, Signal,
    TrackConfig, VersionCycle, compare, detect_signals, estimate_period, lag_bounds, summarise,
    track,
};

const OLD_PLAYS: usize = 2;
/// Period estimation looks three hours back and needs a period before that.
const NEW_PLAYS: usize = 4;
/// The old cycle ends this long before the first signal, as in the service. The new version plays
/// right after it in the same recording, so a comparison that reads on finds the new audio there.
const OLD_CYCLE_CLEARANCE: f64 = 660.0;
/// A signal this close to a change belongs to it, as its edges are good to a window either side.
const SIGNAL_REACH: f64 = 120.0;
/// Lags this close are one, in seconds.
const SAME_LAG: f64 = 1.0;

/// Seconds of audio reported and really there.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Overlap {
    /// Seconds reported.
    pub reported: f64,
    /// Seconds that should be reported.
    pub expected: f64,
    /// Seconds in both.
    pub shared: f64,
}

/// What the analysis made of one case.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// New stretches in the case.
    pub additions: usize,
    /// Of those, the ones reported over at least half their length.
    pub additions_found: usize,
    /// Regions reported as new or copied where nothing changed.
    pub false_regions: usize,
    /// New audio.
    pub added: Overlap,
    /// Added audio that is reported with the class of where it comes from, in seconds.
    pub classed: f64,
    /// Deleted audio.
    pub removed: Overlap,
    /// How far the edges of found additions are off, in seconds.
    pub edge_errors: Vec<f64>,
    /// Whether every self-check passed.
    pub is_checked: bool,
    /// Whether tracking raised a signal at a change. `None` when there is no change.
    pub is_signalled: Option<bool>,
    /// Signals away from any change.
    pub false_signals: usize,
    /// How far the new period is off, in seconds, or none when no period was found.
    pub period_error: Option<f64>,
}

/// Runs the analysis on a case.
pub fn run(case: &Case, seed: u64) -> Outcome {
    let data = recording(case, seed);
    let old_period = seconds(case.old.len());
    let new_period = seconds(case.new.len());
    let change = OLD_PLAYS as f64 * old_period;
    let estimated = new_estimate(&data, old_period);
    let period = estimated.unwrap_or(new_period);
    let config = DiffConfig::default();
    let start = data.end_time() - period - config.window;
    let signals = signals(&data, old_period, change..change + new_period);
    let detected = raised(&signals)
        .iter()
        .map(|(start, _)| *start)
        .min_by(f64::total_cmp)
        .unwrap_or(change);
    let mut versions = vec![VersionCycle {
        id: 1,
        data: &data,
        start: detected - old_period - OLD_CYCLE_CLEARANCE,
        period: old_period,
    }];
    let older = case.older.as_deref().map(|cycle| older(cycle, seed));
    versions.extend(older.as_ref().map(|(data, period)| VersionCycle {
        id: 2,
        data,
        start: OLD_CYCLE_CLEARANCE,
        period: *period,
    }));
    let diff = compare(&data, start, period, &versions, &[], &config);
    let place =
        |stretches: &[Stretch]| occurrences(stretches, change, new_period, start..start + period);
    let added: Vec<Stretch> = case.added.iter().map(|added| added.stretch).collect();
    let outcome = judge(&diff, &place(&added), &case.removed, old_period);
    let classed = case
        .added
        .iter()
        .map(|Added { stretch, origin }| classed(&diff, &place(&[*stretch]), *origin))
        .sum();
    let (is_signalled, false_signals) = judge_signals(&signals, case, change);
    Outcome {
        classed,
        is_signalled,
        false_signals,
        period_error: estimated.map(|period| (period - new_period).abs()),
        ..outcome
    }
}

/// The version before the old one, recorded on its own, and its period.
fn older(cycle: &[f32], seed: u64) -> (Prepared, f64) {
    let mut generator = Generator::new(seed ^ 0x5A5A);
    let values = (0..OLD_PLAYS)
        .flat_map(|_| recorded(cycle, &mut generator, false, false))
        .collect();
    let data = Prepared::new(&Series::complete(0.0, RATE, values));
    (data, seconds(cycle.len()))
}

/// The old version twice and then the new one, with each play recorded on its own.
fn recording(case: &Case, seed: u64) -> Prepared {
    let mut generator = Generator::new(seed ^ 0xA5A5);
    let (is_louder, is_noisy) = (case.kind.is_louder(), case.kind.is_noisy());
    let mut values = Vec::new();
    for _ in 0..OLD_PLAYS {
        values.extend(recorded(&case.old, &mut generator, false, false));
    }
    for _ in 0..NEW_PLAYS {
        values.extend(recorded(&case.new, &mut generator, is_louder, is_noisy));
    }
    Prepared::new(&Series::complete(0.0, RATE, values))
}

fn new_estimate(data: &Prepared, old_period: f64) -> Option<f64> {
    let bounds = lag_bounds(old_period);
    let config = PeriodConfig {
        min_period: bounds.start.max(PeriodConfig::default().min_period),
        max_period: bounds.end,
        ..PeriodConfig::default()
    };
    match estimate_period(data, &config) {
        PeriodEstimate::Found { period, .. } => Some(period),
        PeriodEstimate::NoPeriod { .. } => None,
    }
}

fn signals(data: &Prepared, period: f64, times: std::ops::Range<f64>) -> Vec<Signal> {
    let config = TrackConfig::default();
    let points = track(data, period, times, &config, false);
    detect_signals(data, &summarise(&points, &config), period, &config)
}

/// Places stretches of a cycle that repeats from `first` in stream time, cut to `range`.
fn occurrences(
    stretches: &[Stretch],
    first: f64,
    period: f64,
    range: std::ops::Range<f64>,
) -> Vec<Stretch> {
    (0..NEW_PLAYS)
        .flat_map(|play| {
            let offset = first + play as f64 * period;
            stretches
                .iter()
                .map(move |(start, end)| (start + offset, end + offset))
        })
        .map(|(start, end)| (start.max(range.start), end.min(range.end)))
        .filter(|(start, end)| end > start)
        .collect()
}

fn shared(a: Stretch, b: Stretch) -> f64 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
}

/// Seconds of overlap between two sets, each without overlaps of its own.
fn overlap(reported: &[Stretch], expected: &[Stretch]) -> Overlap {
    let total = |stretches: &[Stretch]| stretches.iter().map(|(start, end)| end - start).sum();
    Overlap {
        reported: total(reported),
        expected: total(expected),
        shared: reported
            .iter()
            .flat_map(|a| expected.iter().map(|b| shared(*a, *b)))
            .sum(),
    }
}

/// Brings a stretch into one turn of a cycle, in two pieces when it crosses the seam.
fn wrapped((start, end): Stretch, period: f64) -> Vec<Stretch> {
    let from = start.rem_euclid(period);
    let to = from + end - start;
    if to <= period {
        vec![(from, to)]
    } else {
        vec![(from, period), (0.0, to - period)]
    }
}

fn judge(diff: &Diff, added: &[Stretch], removed: &[Stretch], old_period: f64) -> Outcome {
    let inserted: Vec<Stretch> = diff
        .regions
        .iter()
        .filter(|region| match region.class {
            RegionClass::Existing => region.moved,
            RegionClass::New | RegionClass::Known | RegionClass::Revival => true,
            RegionClass::NoData | RegionClass::Deleted => false,
        })
        .map(|region| (region.start, region.end))
        .collect();
    // The old version plays from the start of stream time, so its cycle starts at zero.
    let deleted: Vec<Stretch> = diff
        .regions
        .iter()
        .filter(|region| region.class == RegionClass::Deleted)
        .flat_map(|region| wrapped((region.start, region.end), old_period))
        .collect();
    let best = |truth: &Stretch| {
        inserted
            .iter()
            .copied()
            .max_by(|a, b| shared(*a, *truth).total_cmp(&shared(*b, *truth)))
            .filter(|region| shared(*region, *truth) >= (truth.1 - truth.0) / 2.0)
    };
    let found: Vec<(Stretch, Stretch)> = added
        .iter()
        .filter_map(|truth| Some((*truth, best(truth)?)))
        .collect();
    Outcome {
        additions: added.len(),
        additions_found: found.len(),
        false_regions: inserted
            .iter()
            .filter(|region| added.iter().all(|truth| shared(**region, *truth) == 0.0))
            .count(),
        added: overlap(&inserted, added),
        removed: overlap(&deleted, removed),
        edge_errors: found
            .iter()
            .flat_map(|(truth, region)| [(truth.0 - region.0).abs(), (truth.1 - region.1).abs()])
            .collect(),
        is_checked: diff.checks.iter().all(|check| check.passed),
        ..Outcome::default()
    }
}

/// Seconds of `added` that are reported with the class its origin asks for. A copy is right as
/// known material and as a region out of order alike.
fn classed(diff: &Diff, added: &[Stretch], origin: Origin) -> f64 {
    let is_right = |region: &&Region| match origin {
        Origin::New => region.class == RegionClass::New,
        Origin::OldVersion => region.class == RegionClass::Known || region.moved,
        Origin::OlderVersion => region.class == RegionClass::Revival,
    };
    let right: Vec<Stretch> = diff
        .regions
        .iter()
        .filter(is_right)
        .map(|region| (region.start, region.end))
        .collect();
    overlap(&right, added).shared
}

/// Where signals lie. A lost track only widens the search, so it is no signal here, as in the
/// service. Nor is a lag that comes back after repeated material, as it was signalled before.
fn raised(signals: &[Signal]) -> Vec<Stretch> {
    let window = TrackConfig::default().window;
    let mut settled: Vec<f64> = Vec::new();
    signals
        .iter()
        .filter_map(|signal| match signal {
            Signal::LagShift { start, delta, .. } => {
                let is_known = settled.iter().any(|lag| (lag - delta).abs() <= SAME_LAG);
                settled.push(*delta);
                (!is_known).then_some((*start, *start))
            }
            Signal::Unmatched { start, end } => Some((*start, *end + window)),
            Signal::LostTrack { .. } => None,
        })
        .collect()
}

/// Returns whether a change was signalled, and the number of signals that belong to none.
fn judge_signals(signals: &[Signal], case: &Case, change: f64) -> (Option<bool>, usize) {
    let raised = raised(signals);
    let near = |signal: &Stretch| {
        case.changed_at.iter().any(|(start, end)| {
            signal.0 <= change + end + SIGNAL_REACH && signal.1 >= change + start - SIGNAL_REACH
        })
    };
    let at_change = raised.iter().filter(|signal| near(signal)).count();
    (
        case.kind.is_change().then_some(at_change > 0),
        raised.len() - at_change,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{Kind, case};

    fn region(class: RegionClass, start: f64, end: f64) -> Region {
        Region {
            class,
            start,
            end,
            shift: None,
            version: None,
            match_start: None,
            moved: false,
        }
    }

    fn diff(regions: Vec<Region>) -> Diff {
        Diff {
            regions,
            shift_changes: Vec::new(),
            video_boundaries: Vec::new(),
            checks: Vec::new(),
        }
    }

    #[test]
    fn a_region_over_the_truth_is_found_with_its_edge_errors() {
        let result = diff(vec![region(RegionClass::New, 95.0, 210.0)]);

        let outcome = judge(&result, &[(100.0, 200.0)], &[], 1_000.0);

        assert_eq!((outcome.additions_found, outcome.false_regions), (1, 0));
        assert_eq!(outcome.edge_errors, [5.0, 10.0]);
        assert_eq!(outcome.added.shared, 100.0);
        assert_eq!(outcome.added.reported, 115.0);
    }

    #[test]
    fn a_region_over_less_than_half_of_the_truth_does_not_find_it() {
        let result = diff(vec![region(RegionClass::New, 170.0, 200.0)]);

        let outcome = judge(&result, &[(100.0, 200.0)], &[], 1_000.0);

        assert_eq!((outcome.additions_found, outcome.false_regions), (0, 0));
    }

    #[test]
    fn a_region_where_nothing_changed_is_false() {
        let result = diff(vec![region(RegionClass::New, 300.0, 400.0)]);

        let outcome = judge(&result, &[(100.0, 200.0)], &[], 1_000.0);

        assert_eq!((outcome.additions_found, outcome.false_regions), (0, 1));
    }

    #[test]
    fn added_audio_counts_only_under_the_class_of_its_origin() {
        let result = diff(vec![
            region(RegionClass::Known, 100.0, 160.0),
            region(RegionClass::New, 160.0, 200.0),
        ]);
        let seconds = |origin| classed(&result, &[(100.0, 200.0)], origin);

        assert_eq!(seconds(Origin::OldVersion), 60.0);
        assert_eq!(seconds(Origin::New), 40.0);
        assert_eq!(seconds(Origin::OlderVersion), 0.0);
    }

    #[test]
    fn a_deleted_region_across_the_seam_is_judged_on_both_sides() {
        let result = diff(vec![region(RegionClass::Deleted, 950.0, 1_050.0)]);

        let outcome = judge(&result, &[], &[(960.0, 1_000.0), (0.0, 50.0)], 1_000.0);

        assert_eq!(outcome.removed.shared, 90.0);
        assert_eq!(outcome.removed.reported, 100.0);
    }

    #[test]
    fn an_insertion_is_found_from_the_recording_on() {
        let outcome = run(&case(Kind::Insertion, 1), 1);

        assert_eq!((outcome.additions, outcome.additions_found), (1, 1));
        assert_eq!(outcome.is_signalled, Some(true));
        assert!(outcome.period_error.is_some_and(|error| error < 1.0));
    }
}
