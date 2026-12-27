//! Tracking on synthetic streams.

use super::super::series::Series;
use super::super::synthetic::{content, prepared};
use super::*;

const P: f64 = 3000.0;

fn config() -> TrackConfig {
    TrackConfig {
        min_shift_seconds: 300.0,
        ..TrackConfig::default()
    }
}

fn lag(value: f64) -> Match {
    Match::Lag {
        lag: value,
        score: 0.9,
    }
}

fn points(values: &[Match]) -> Vec<TrackPoint> {
    values
        .iter()
        .enumerate()
        .map(|(index, found)| TrackPoint {
            time: index as f64 * 30.0,
            found: *found,
        })
        .collect()
}

fn empty() -> Prepared {
    prepared(&[])
}

fn signals_of(data: &Prepared, from: f64) -> (Vec<LagRun>, Vec<Signal>) {
    signals_with(data, from, &config())
}

fn signals_with(data: &Prepared, from: f64, config: &TrackConfig) -> (Vec<LagRun>, Vec<Signal>) {
    let tracked = track(data, P, from..data.end_time() - 60.0, config, false);
    let runs = summarise(&tracked, config);
    let signals = detect_signals(data, &runs, P, config);
    (runs, signals)
}

fn shifts(signals: &[Signal]) -> Vec<f64> {
    signals
        .iter()
        .filter_map(|signal| match signal {
            Signal::LagShift { delta, .. } => Some(*delta),
            _ => None,
        })
        .collect()
}

#[test]
fn bounds_keep_zero_and_double_out_of_range() {
    assert_eq!(lag_bounds(36_000.0), 25_200.0..46_800.0);
    assert_eq!(lag_bounds(3_000.0), 1_500.0..4_500.0);
}

#[test]
fn a_steady_loop_raises_nothing() {
    let data = prepared(&content(1, P).repeat(3));

    let (runs, signals) = signals_of(&data, P + 10.0);

    assert_eq!(signals, []);
    assert_eq!(runs.len(), 1);
    assert!((runs[0].lag.unwrap() - P).abs() < 0.2);
}

#[test]
fn growth_settles_at_the_new_lag() {
    let cycle = content(2, P);
    let insert = content(3, 500.0);
    let data = prepared(&[&cycle[..], &cycle[..12_000], &insert, &cycle[12_000..]].concat());

    let (_, signals) = signals_of(&data, P + 10.0);

    let found = shifts(&signals);
    assert_eq!(found.len(), 1, "{signals:?}");
    assert!((found[0] - 500.0).abs() < 0.2, "{found:?}");
    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::Unmatched { .. }))
    );
}

#[test]
fn shrinkage_is_seen_below_the_period() {
    let cycle = content(4, P);
    let shorter: Vec<f32> = [&cycle[..12_000], &cycle[20_000..]].concat();
    let data = prepared(&[&cycle[..], &shorter[..], &shorter[..]].concat());

    let (_, signals) = signals_of(&data, P + 1300.0);

    let found = shifts(&signals);
    assert!(!found.is_empty(), "{signals:?}");
    assert!((found[0] + 800.0).abs() < 0.2, "{found:?}");
}

#[test]
fn a_net_zero_replacement_is_caught_by_unmatched_points() {
    let cycle = content(5, P);
    let replacement = content(6, 211.0);
    let data = prepared(&[&cycle[..], &cycle[..12_000], &replacement, &cycle[14_110..]].concat());

    let (_, signals) = signals_of(&data, P + 10.0);

    assert_eq!(shifts(&signals), Vec::<f64>::new());
    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::Unmatched { .. })),
        "{signals:?}"
    );
}

#[test]
fn flat_music_that_matches_poorly_is_not_new() {
    let flat: Vec<f32> = (0..3_000)
        .map(|index| 9.0 + ((index * 7919) % 13) as f32 * 0.01)
        .collect();
    let cycle = [&content(20, 1200.0)[..], &flat, &content(21, 1500.0)].concat();
    let shifted: Vec<f32> = flat.iter().rev().copied().collect();
    let later = [&cycle[..12_000], &shifted, &cycle[15_000..]].concat();
    let data = prepared(&[&cycle[..], &later[..]].concat());

    let (runs, signals) = signals_of(&data, P + 10.0);

    assert_eq!(signals, [], "{runs:?}");
}

#[test]
fn a_replaced_video_signals_only_that_video() {
    let gap = vec![0.0; 20];
    // Recordings of flat audio correlate at about 0.7.
    let flat = |seed: u64| -> Vec<f32> {
        let shared = content(58 + seed % 2, 600.0);
        shared
            .iter()
            .zip(content(seed, 600.0))
            .map(|(value, noise)| 9.0 + (value - 8.0) * 0.25 + (noise - 8.0) * 0.16)
            .collect()
    };
    let song = content(20, 200.0);
    let other = content(21, 200.0);
    let cycle = |middle: &[f32], noise: u64| {
        [
            content(22, 1000.0).as_slice(),
            &gap,
            &flat(noise),
            &gap,
            middle,
            &gap,
            &flat(noise + 1),
            &gap,
            content(23, 1000.0).as_slice(),
        ]
        .concat()
    };
    let old = cycle(&song, 30);
    let new = cycle(&other, 40);
    let period = old.len() as f64 / 10.0;
    let data = prepared(&[old, new].concat());
    let config = TrackConfig::default();
    let points = track(
        &data,
        period,
        period..2.0 * period - config.window,
        &config,
        false,
    );
    let runs = summarise(&points, &config);

    let signals = detect_signals(&data, &runs, period, &config);

    let song_start = period + 1602.0 + 2.0;
    let [Signal::Unmatched { start, end }] = signals[..] else {
        panic!("{signals:?}");
    };
    assert!((start - song_start).abs() < 5.0, "{start}");
    assert!(
        (end + config.window - (song_start + 200.0)).abs() < 5.0,
        "{end}"
    );
}

#[test]
fn a_replacement_as_short_as_a_window_is_placed() {
    let cycle = content(60, P);
    let later = [&cycle[..12_000], &content(61, 60.0), &cycle[12_600..]].concat();

    let (runs, signals) = signals_of(&prepared(&[&cycle[..], &later].concat()), P);

    let [Signal::Unmatched { start, end }] = signals[..] else {
        panic!("{signals:?} {runs:?}");
    };
    assert!((start - (P + 1_200.0)).abs() < 5.0, "{start}");
    assert!((end - start).abs() < 5.0, "{start}..{end}");
}

#[test]
fn a_few_seconds_that_differ_signal_nothing() {
    let cycle = content(62, P);
    let later = [&cycle[..12_000], &content(63, 20.0), &cycle[12_200..]].concat();

    let (runs, signals) = signals_of(&prepared(&[&cycle[..], &later].concat()), P);

    assert_eq!(signals, [], "{runs:?}");
}

#[test]
fn a_change_of_volume_signals_nothing() {
    let cycle = content(64, P);
    let louder = cycle[12_000..].iter().map(|value| value + 0.35);
    let later: Vec<f32> = cycle[..12_000].iter().copied().chain(louder).collect();

    let (runs, signals) = signals_of(&prepared(&[&cycle[..], &later].concat()), P);

    assert_eq!(signals, [], "{runs:?}");
}

#[test]
fn a_replacement_that_matches_elsewhere_is_caught() {
    let cycle = content(22, P);
    let later = [&cycle[..6_000], &cycle[20_000..22_110], &cycle[8_110..]].concat();
    let data = prepared(&[&cycle[..], &later[..]].concat());

    let (_, signals) = signals_of(&data, P + 10.0);

    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::Unmatched { .. })),
        "{signals:?}"
    );
}

#[test]
fn a_replacement_still_playing_at_the_end_is_caught() {
    let cycle = content(23, P);
    let later = [&cycle[..12_000], &content(24, 300.0)[..]].concat();
    let data = prepared(&[&cycle[..], &later[..]].concat());

    let (_, signals) = signals_of(&data, P + 10.0);

    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::Unmatched { .. })),
        "{signals:?}"
    );
}

#[test]
fn a_lag_that_settles_and_returns_is_not_new_content() {
    let data = prepared(&content(25, 6000.0));
    let config = config();
    let run = |start: f64, points: usize, lag: f64| LagRun {
        start,
        end: start + (points - 1) as f64 * config.step,
        kind: RunKind::Lag,
        lag: Some(lag),
        points,
    };
    let runs = [
        run(3200.0, 20, P),
        run(3800.0, 30, P + 500.0),
        run(4700.0, 20, P),
    ];

    let signals = detect_signals(&data, &runs, P, &config);

    assert!(
        !signals
            .iter()
            .any(|signal| matches!(signal, Signal::Unmatched { .. })),
        "{signals:?}"
    );
}

#[test]
fn a_recording_gap_raises_nothing_a_cycle_later() {
    let cycle = content(7, P);
    let mut series = Series::complete(0.0, 10.0, cycle.repeat(3));
    series.valid[12_000..15_000].fill(false);
    let data = Prepared::new(&series);

    let (runs, signals) = signals_of(&data, P + 10.0);

    assert_eq!(signals, [], "{runs:?}");
    assert!(runs.iter().any(|run| run.kind == RunKind::NoData));
}

#[test]
fn repeated_material_shows_as_an_outlier_and_not_a_shift() {
    let found = [lag(P), lag(P), lag(P), lag(944.0), lag(P), lag(P)];
    let config = config();

    let runs = summarise(&points(&found), &config);

    assert_eq!(runs[1].kind, RunKind::Outlier);
    assert_eq!(
        shifts(&detect_signals(&empty(), &runs, P, &config)),
        Vec::<f64>::new()
    );
}

#[test]
fn a_long_run_is_never_an_outlier() {
    let found = vec![lag(P + 100.0); 8];

    assert_eq!(summarise(&points(&found), &config())[0].kind, RunKind::Lag);
}

#[test]
fn short_unmatched_stretches_do_not_signal() {
    let found = [
        lag(P),
        Match::NoMatch,
        Match::NoMatch,
        Match::NoMatch,
        lag(P),
    ];
    let config = config();

    let runs = summarise(&points(&found), &config);

    assert_eq!(detect_signals(&empty(), &runs, P, &config), []);
}

#[test]
fn no_data_is_never_evidence() {
    let found = [
        lag(P),
        Match::NoData,
        Match::NoData,
        Match::NoData,
        Match::NoData,
        Match::NoData,
        lag(P),
    ];
    let config = config();

    let runs = summarise(&points(&found), &config);

    assert_eq!(detect_signals(&empty(), &runs, P, &config), []);
}

#[test]
fn a_long_outage_is_not_lost_track() {
    let mut found = vec![lag(P)];
    found.extend(vec![Match::NoData; 80]);
    found.push(lag(P));
    let config = config();

    let runs = summarise(&points(&found), &config);

    assert_eq!(detect_signals(&empty(), &runs, P, &config), []);
}

#[test]
fn a_long_stretch_without_a_stable_run_loses_track() {
    let mut found = vec![lag(P)];
    found.extend(vec![Match::NoMatch; 80]);
    found.push(lag(P));
    let config = config();

    let runs = summarise(&points(&found), &config);
    let signals = detect_signals(&empty(), &runs, P, &config);

    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::LostTrack { .. })),
        "{signals:?}"
    );
}

#[test]
fn losing_track_at_the_end_of_the_data_is_reported() {
    let mut found = vec![lag(P)];
    found.extend(vec![Match::NoMatch; 80]);
    let config = config();

    let runs = summarise(&points(&found), &config);
    let signals = detect_signals(&empty(), &runs, P, &config);

    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::LostTrack { .. })),
        "{signals:?}"
    );
}

#[test]
fn a_long_insertion_is_found_by_widening() {
    let cycle = content(8, P);
    let insert = content(9, 4000.0);
    let data = prepared(&[&cycle[..], &cycle[..12_000], &insert, &cycle[12_000..]].concat());
    let config = config();
    let from = 2.0 * P + 4100.0 - 1200.0;

    let normal = track(&data, P, from..from + 300.0, &config, false);
    let wide = track(&data, P, from..from + 300.0, &config, true);

    assert!(
        normal
            .iter()
            .all(|point| !matches!(point.found, Match::Lag { .. }))
    );
    assert!(wide.iter().all(|point| {
        matches!(point.found, Match::Lag { lag, .. } if (lag - (P + 4000.0)).abs() < 0.2)
    }));
}

#[test]
fn narrowing_brackets_an_insertion() {
    let cycle = content(10, P);
    let insert = content(11, 500.0);
    let data = prepared(&[&cycle[..], &cycle[..12_000], &insert, &cycle[12_000..]].concat());

    let bounds = narrow_change(&data, 4000.0..5000.0, P, P + 500.0, &config());

    let (start, end) = (bounds.start.unwrap(), bounds.end.unwrap());
    assert!((start - 4200.0).abs() < 60.0, "{start}");
    assert!((end - 4700.0).abs() < 60.0, "{end}");
}

#[test]
fn a_signal_ends_a_window_before_the_new_audio_does() {
    let cycle = content(24, 2000.0);
    let replacement = content(25, 300.0);
    let new = [&cycle[..10_000], &replacement, &cycle[13_000..]].concat();
    let data = prepared(&[cycle.as_slice(), &new].concat());
    let config = TrackConfig::default();
    let points = track(
        &data,
        2000.0,
        2000.0..4000.0 - config.window,
        &config,
        false,
    );
    let runs = summarise(&points, &config);

    let signals = detect_signals(&data, &runs, 2000.0, &config);

    let [Signal::Unmatched { end, .. }] = signals[..] else {
        panic!("{signals:?}");
    };
    assert!((end - (3_300.0 - config.window)).abs() < 3.0, "{end}");
}

/// A cycle whose stretch at 1,200 s also plays 700 s later, where it matches better one cycle on.
fn with_repeat() -> (Vec<f32>, Vec<f32>) {
    let mut old = content(80, P);
    let clip = old[19_000..23_000].to_vec();
    let mut new = old.clone();
    new[12_000..16_000].copy_from_slice(&clip);
    let differs = content(81, 400.0);
    for (at, (value, other)) in (12_000..16_000).zip(clip.iter().zip(&differs)) {
        old[at] = value + (other - 8.0) * 0.3;
    }
    (old, new)
}

#[test]
fn a_pass_that_ends_soon_after_repeated_material_signals_nothing() {
    let (old, new) = with_repeat();
    let data = prepared(&[&old[..], &new[..18_000]].concat());

    let (runs, signals) = signals_with(&data, P + 10.0, &TrackConfig::default());

    let repeated = runs.iter().filter(|run| run.points >= 10).count();
    assert_eq!(repeated, 2, "{runs:?}");
    assert_eq!(signals, []);
}

#[test]
fn new_audio_soon_after_repeated_material_signals_when_the_pass_ends_in_it() {
    let (old, new) = with_repeat();
    let data = prepared(&[&old[..], &new[..16_000], &content(82, 250.0)].concat());

    let (_, signals) = signals_with(&data, P + 10.0, &TrackConfig::default());

    assert!(
        signals
            .iter()
            .any(|signal| matches!(signal, Signal::Unmatched { .. })),
        "{signals:?}"
    );
}

#[test]
fn a_slip_of_a_few_seconds_signals_nothing() {
    let cycle = content(83, P);
    let data = prepared(&[&cycle[..], &cycle[..14_000], &cycle[14_041..]].concat());

    let (runs, signals) = signals_of(&data, P + 10.0);

    assert!(runs.len() > 1, "{runs:?}");
    assert_eq!(signals, []);
}

#[test]
fn a_replacement_a_few_seconds_longer_signals_with_no_lag_shift() {
    let cycle = content(84, P);
    let song = content(85, 214.0);
    let data = prepared(&[&cycle[..], &cycle[..12_000], &song, &cycle[14_110..]].concat());

    let (_, signals) = signals_of(&data, P + 10.0);

    assert_eq!(shifts(&signals), Vec::<f64>::new());
    assert!(
        matches!(signals[..], [Signal::Unmatched { start, .. }] if (start - 4_200.0).abs() < 90.0),
        "{signals:?}"
    );
}

/// Three cycles of a playlist, where the second leaves out `seconds` from `at`. Those stay out
/// of the third too when `is_removed`.
fn shortened(at: usize, seconds: usize, is_removed: bool) -> Vec<f32> {
    let cycle = content(6, 3000.0);
    let short = [&cycle[..at * 10], &cycle[(at + seconds) * 10..]].concat();
    let third = if is_removed { &short } else { &cycle };
    [&cycle[..], &short, third, third].concat()
}

/// Passes that each see ten minutes more, and look back half an hour.
fn signals_of_passes(values: &[f32]) -> Vec<Signal> {
    (3600..=values.len() / 10)
        .step_by(600)
        .flat_map(|end| {
            let data = prepared(&values[..end * 10]);
            signals_of(&data, (end as f64 - 1860.0).max(P)).1
        })
        .collect()
}

#[test]
fn a_skip_of_playback_signals_nothing_in_any_pass() {
    for seconds in [20, 44, 62, 85] {
        let signals = signals_of_passes(&shortened(1200, seconds, false));
        assert_eq!(signals, [], "a skip of {seconds} s");
    }
}

#[test]
fn a_short_video_that_stays_away_signals_from_where_it_was() {
    for seconds in [20, 44, 62, 85] {
        let signals = signals_of_passes(&shortened(1200, seconds, true));
        assert!(!signals.is_empty(), "{seconds} s removed");
        for signal in signals {
            let Signal::LagShift { start, delta, .. } = signal else {
                panic!("{signal:?}");
            };
            assert!((delta + seconds as f64).abs() < 1.0, "{delta}");
            assert!((start - 4200.0).abs() <= 60.0, "{start}");
        }
    }
}

#[test]
fn a_shorter_replacement_signals_at_once() {
    let cycle = content(6, 3000.0);
    let new = content(7, 45.0);
    let values = [&cycle[..], &cycle[..12_000], &new, &cycle[12_900..]].concat();
    let data = prepared(&values);
    assert!(
        shifts(&signals_of(&data, P).1)
            .iter()
            .any(|delta| (delta + 45.0).abs() < 1.0)
    );
}

#[test]
fn a_longer_removal_signals_at_once() {
    let values = shortened(1200, 120, false);
    let data = prepared(&values[..58_000]);
    assert!(
        shifts(&signals_of(&data, P).1)
            .iter()
            .any(|delta| (delta + 120.0).abs() < 1.0)
    );
}

#[test]
fn a_skip_after_a_change_of_volume_signals_nothing() {
    let mut values = shortened(1200, 44, false);
    values[30_000..].iter_mut().for_each(|value| *value += 0.5);
    assert_eq!(signals_of_passes(&values), []);
}

#[test]
fn an_addition_that_matches_here_and_there_is_dated_from_its_start() {
    let cycle = content(70, P);
    let mut added = content(71, 780.0);
    // For 90 seconds in every 150 it plays like some place in the cycle.
    for (index, copied) in [21_000, 9_000, 25_000, 14_000, 5_000]
        .into_iter()
        .enumerate()
    {
        let at = 600 + index * 1_500;
        added[at..at + 900].copy_from_slice(&cycle[copied..copied + 900]);
    }
    let data = prepared(&[&cycle[..], &cycle, &added, &cycle[..12_000]].concat());

    let (runs, signals) = signals_of(&data, P + 10.0);

    let unmatched = |run: &LagRun| run.kind == RunKind::Unmatched;
    assert!(
        runs.iter()
            .all(|run| !unmatched(run) || run.points < config().min_unmatched_points),
        "{runs:?}"
    );
    assert_eq!(shifts(&signals).len(), 1, "{signals:?}");
    let start = signals
        .iter()
        .filter_map(|signal| match signal {
            Signal::Unmatched { start, .. } => Some(*start),
            _ => None,
        })
        .min_by(f64::total_cmp);
    assert!(
        start.is_some_and(|start| (start - 2.0 * P).abs() <= 60.0),
        "{signals:?}"
    );
}
