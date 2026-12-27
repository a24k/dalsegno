//! Comparing a cycle against stored versions, and checking the answer (FR-N5, FR-N8).
//!
//! A search finds the shifts at which the versions play, [`align`] cuts the cycle into stretches
//! at them, and what is left is new. The previous version comes first. What it leaves is then
//! searched for in all of it, wherever it plays, and in each older version (FR-N5).

use super::ncc::{Correlator, MIN_REFERENCE_DEVIATION};
use super::period::clusters;
use super::series::Prepared;
use super::videos::{nearest_silence, silence_centres};
use align::{Alignment, Segment, State};
use rayon::prelude::*;
use serde::Serialize;

mod align;

/// A silence this close to the edge of a region belongs to the edge, in seconds.
const EDGE_MARGIN: f64 = 5.0;
/// The name of the check on silences.
const SILENCE_CHECK: &str = "silences recur at the matched shift";
/// How far from the expected place a silence may lie, in seconds. Shifts within a region differ
/// by up to the shift tolerance.
const SILENCE_REACH: f64 = 3.5;
/// Share of silences that may be missing, as level around them can differ between versions.
const SILENCE_TOLERANCE: f64 = 0.1;

/// The second search reads shorter windows, at smaller steps, as it looks for single videos. In
/// seconds.
const SEARCH_WINDOW: f64 = 30.0;
const SEARCH_STEP: f64 = 10.0;
/// Shorter matches are chance or a jingle, and stay new, in seconds.
const MIN_SEARCHED_SECONDS: f64 = 45.0;
/// Another recording of the same song matches in most places, but not in all. This share of the
/// blocks of a match may differ: the same audio has under 0.03, and another recording from 0.16.
const MAX_SEARCHED_AGAINST: f64 = 0.1;
/// New audio shorter than this beside a match is its blurred edge, in seconds.
const MIN_LEFT_SECONDS: f64 = 10.0;

/// Comparison parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffConfig {
    /// Window, in seconds.
    pub window: f64,
    /// Seconds between windows.
    pub step: f64,
    /// Score that counts as a match.
    pub threshold: f32,
    /// Shifts within this many seconds belong to one region.
    pub shift_tolerance: f64,
    /// A shift held for less than this in all is a chance match, in seconds. This must outlast
    /// repeated material, which matches its other occurrences for as long as it plays.
    pub min_shift_seconds: f64,
    /// How far a self-check may be off, in seconds.
    pub check_tolerance: f64,
    /// A stretch of the old cycle shorter than this is not reported as deleted, in seconds.
    pub min_deleted_seconds: f64,
    /// The same when nothing was inserted, in seconds. A skip of playback looks just like a short
    /// deletion, so one is left to the checks, which then fail and have the next cycle decide.
    pub min_deleted_alone_seconds: f64,
    /// How far one moved edge can be off, in seconds. Lengths inherit this per edge.
    pub edge_tolerance: f64,
    /// How far an edge moves to the silence between two videos, in seconds.
    pub edge_reach: f64,
}

impl Default for DiffConfig {
    fn default() -> Self {
        Self {
            window: 60.0,
            step: 30.0,
            threshold: 0.7,
            shift_tolerance: 3.0,
            min_shift_seconds: 300.0,
            check_tolerance: 5.0,
            min_deleted_seconds: 20.0,
            min_deleted_alone_seconds: 60.0,
            edge_tolerance: 3.0,
            edge_reach: 5.0,
        }
    }
}

/// One stored version to search in.
#[derive(Debug, Clone, Copy)]
pub struct VersionCycle<'a> {
    /// Caller's identifier.
    pub id: i64,
    /// Series holding the version's audio.
    pub data: &'a Prepared,
    /// Start of the cycle, in that series' stream time.
    pub start: f64,
    /// The version's period.
    pub period: f64,
}

/// A registered recurring clip (FR-N7).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct KnownClip {
    /// Where the clip occurs in the current cycle, in stream time.
    pub start: f64,
    /// End of that occurrence.
    pub end: f64,
}

/// What a region of the cycle is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionClass {
    /// In the previous version.
    Existing,
    /// Nowhere in the previous version, but in an older one.
    Revival,
    /// Out of its order in the previous version, or a registered clip.
    Known,
    /// Found nowhere.
    New,
    /// Silence or a recording gap, which says nothing either way (D-05).
    NoData,
    /// In the previous version, with no counterpart now.
    Deleted,
}

/// One stretch of the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Region {
    /// What it is.
    pub class: RegionClass,
    /// Start. For `Deleted`, in the previous version's time.
    pub start: f64,
    /// End.
    pub end: f64,
    /// `time - time in the matched version`, modulo that version's period.
    pub shift: Option<f64>,
    /// The matched version.
    pub version: Option<i64>,
    /// Where the region starts in the matched version.
    pub match_start: Option<f64>,
    /// Whether this is a copy out of the previous version's order, such as repeated material
    /// placed in front of an addition. It counts as inserted.
    pub moved: bool,
}

/// One automatic check of the result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SelfCheck {
    /// What was checked.
    pub name: String,
    /// The expected value.
    pub expected: f64,
    /// The measured value.
    pub actual: f64,
    /// Allowed difference.
    pub tolerance: f64,
    /// Whether it held. A failure asks for human review and never blocks.
    pub passed: bool,
}

/// The result of a comparison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diff {
    /// Regions in time order, then deleted ones.
    pub regions: Vec<Region>,
    /// Changes of shift along the regions that keep the previous version's order.
    pub shift_changes: Vec<f64>,
    /// Silences inside new, revival and known regions, in time order. One region can join several videos, and
    /// which ones belong together is a person's call (FR-N13).
    pub video_boundaries: Vec<f64>,
    /// The checks of FR-N8.
    pub checks: Vec<SelfCheck>,
}

/// Where one window of the cycle matched.
#[derive(Debug, Clone, Copy)]
struct Found {
    shift: f64,
    /// How much higher the level of the cycle is there.
    gain: f64,
}

/// Compares the cycle of `period` seconds at `start` in `current` against `versions`, the
/// previous version first.
pub fn compare(
    current: &Prepared,
    start: f64,
    period: f64,
    versions: &[VersionCycle<'_>],
    known: &[KnownClip],
    config: &DiffConfig,
) -> Diff {
    let in_order = versions.first().map_or_else(
        || {
            vec![Segment {
                state: State::Unmatched,
                start,
                end: start + period,
            }]
        },
        |previous| align(current, start, period, previous, config, 1.0),
    );
    let mut classified: Vec<Region> = in_order
        .iter()
        .map(|segment| classify(segment, versions.first()))
        .collect();
    if let Some(previous) = versions.first() {
        classified = search_new(&classified, current, previous, RegionClass::Known, config);
    }
    let classified = with_known_clips(&classified, known);
    let refined = snap_edges(&classified, current, config);
    let regions = mark_moved(&refined, versions);
    let shift_changes = shift_changes(&regions, versions);
    let deleted = deleted_regions(&regions, versions, config);
    let inserted: f64 = regions
        .iter()
        .filter(|region| is_inserted(region))
        .map(|region| region.end - region.start)
        .sum();
    let removed: f64 = deleted.iter().map(|region| region.end - region.start).sum();
    let change = versions
        .first()
        .map_or(0.0, |previous| period - previous.period);
    let edges = 2 * (regions.iter().filter(|region| is_inserted(region)).count() + deleted.len());
    let mut checks = vec![
        check(
            "shift changes sum to the period change",
            change,
            shift_changes.iter().sum(),
            config.check_tolerance,
        ),
        check(
            "inserted minus deleted equals the period change",
            change,
            inserted - removed,
            config
                .check_tolerance
                .max(edges as f64 * config.edge_tolerance),
        ),
    ];
    checks.extend(silences_recur(&regions, current, versions));
    let video_boundaries = boundaries_inside_added(&regions, current);
    let mut regions = with_match_starts(&regions, versions);
    regions.extend(deleted);
    let mut diff = Diff {
        regions,
        shift_changes,
        video_boundaries,
        checks,
    };
    for older in versions.iter().skip(1) {
        diff.search_older(current, older, known, config);
    }
    diff
}

impl Diff {
    /// Whether an older version could still explain some of what is new.
    pub fn is_searchable(&self) -> bool {
        self.regions.iter().any(is_searchable)
    }

    /// Marks what registered clips explain as known.
    pub fn name_known(&mut self, known: &[KnownClip]) {
        self.regions = with_known_clips(&self.regions, known);
    }

    /// Searches what is still new in a version before the ones compared so far, as `compare` does
    /// with those it is given. So a caller needs only one of them in memory at a time.
    pub fn search_older(
        &mut self,
        current: &Prepared,
        older: &VersionCycle<'_>,
        known: &[KnownClip],
        config: &DiffConfig,
    ) {
        if !self.is_searchable() {
            return;
        }
        // Deleted regions come last and are in another version's time.
        let end = self
            .regions
            .iter()
            .position(|region| region.class == RegionClass::Deleted)
            .unwrap_or(self.regions.len());
        let deleted = self.regions.split_off(end);
        let searched = search_new(&self.regions, current, older, RegionClass::Revival, config);
        if searched == self.regions {
            // Moving the edges to silences again would only make them drift.
            self.regions.extend(deleted);
            return;
        }
        let named = with_known_clips(&searched, known);
        let refined = snap_edges(&named, current, config);
        self.video_boundaries = boundaries_inside_added(&refined, current);
        self.regions = with_match_starts(&refined, &[*older]);
        self.regions.extend(deleted);
    }
}

fn is_searchable(region: &Region) -> bool {
    region.class == RegionClass::New && region.end - region.start >= MIN_SEARCHED_SECONDS
}

/// Marks added regions that are registered clips for the most part.
fn with_known_clips(regions: &[Region], known: &[KnownClip]) -> Vec<Region> {
    regions
        .iter()
        .map(|region| {
            let is_added = matches!(region.class, RegionClass::New | RegionClass::Revival);
            Region {
                class: if is_added && overlaps_known(region.start, region.end, known) {
                    RegionClass::Known
                } else {
                    region.class
                },
                ..*region
            }
        })
        .collect()
}

/// Cuts a stretch of `current` by what plays in `version`.
fn align(
    current: &Prepared,
    start: f64,
    period: f64,
    version: &VersionCycle<'_>,
    config: &DiffConfig,
    max_against: f64,
) -> Vec<Segment> {
    let votes = match_windows(current, start, period, version, config);
    Alignment {
        current,
        start,
        period,
        version: *version,
        shift_tolerance: config.shift_tolerance,
        min_seconds: config.min_shift_seconds,
        max_against,
    }
    .segments(&votes)
}

/// Searches each new region by itself in all of `version`, and gives what is found there `class`.
fn search_new(
    regions: &[Region],
    current: &Prepared,
    version: &VersionCycle<'_>,
    class: RegionClass,
    config: &DiffConfig,
) -> Vec<Region> {
    let config = DiffConfig {
        window: SEARCH_WINDOW,
        step: SEARCH_STEP,
        min_shift_seconds: MIN_SEARCHED_SECONDS,
        ..*config
    };
    let mut searched = Vec::with_capacity(regions.len());
    for region in regions {
        let length = region.end - region.start;
        if !is_searchable(region) {
            searched.push(*region);
            continue;
        }
        let found = align(
            current,
            region.start,
            length,
            version,
            &config,
            MAX_SEARCHED_AGAINST,
        );
        let is_match = |segment: &Segment| matches!(segment.state, State::Matched { .. });
        if !found.iter().any(is_match) {
            searched.push(*region);
            continue;
        }
        let pieces = without_short_ends(&found);
        searched.extend(pieces.iter().map(|segment| Region {
            class: match segment.state {
                State::Matched { .. } => class,
                State::Unmatched => RegionClass::New,
                State::NoData => RegionClass::NoData,
            },
            ..classify(segment, Some(version))
        }));
    }
    searched
}

/// Gives unmatched audio at either end that is too short to be a video to the match beside it.
fn without_short_ends(segments: &[Segment]) -> Vec<Segment> {
    let is_short = |segment: &Segment| {
        segment.state == State::Unmatched && segment.end - segment.start < MIN_LEFT_SECONDS
    };
    let mut kept = segments.to_vec();
    if let [first, second, ..] = kept[..]
        && is_short(&first)
    {
        kept.remove(0);
        kept[0] = Segment {
            start: first.start,
            ..second
        };
    }
    if let [.., second, last] = kept[..]
        && is_short(&last)
    {
        kept.pop();
        if let Some(end) = kept.last_mut() {
            *end = Segment {
                end: last.end,
                ..second
            };
        }
    }
    kept
}

/// Sets where each region starts in its version from its shift, as moving an edge leaves the
/// value from before the move.
fn with_match_starts(regions: &[Region], versions: &[VersionCycle<'_>]) -> Vec<Region> {
    regions
        .iter()
        .map(|region| {
            let cycle = versions
                .iter()
                .find(|cycle| Some(cycle.id) == region.version);
            let found = cycle.zip(region.shift).map(|(cycle, shift)| {
                cycle.start + (region.start - shift - cycle.start).rem_euclid(cycle.period)
            });
            Region {
                match_start: found.or(region.match_start),
                ..*region
            }
        })
        .collect()
}

/// Returns the silences of a region, leaving out the ones at its edges. They are found over the
/// whole region first, as a silence cut by a narrower range has a false middle.
fn silences_inside(region: &Region, current: &Prepared) -> Vec<f64> {
    let inside = (region.start + EDGE_MARGIN)..(region.end - EDGE_MARGIN);
    silence_centres(current, region.start, region.end)
        .into_iter()
        .filter(|time| inside.contains(time))
        .collect()
}

/// Reports the silences inside added regions. An edge between two of them is a boundary already.
fn boundaries_inside_added(regions: &[Region], current: &Prepared) -> Vec<f64> {
    regions
        .iter()
        .filter(|region| region.class != RegionClass::Existing && is_inserted(region))
        .flat_map(|region| silences_inside(region, current))
        .collect()
}

/// Checks that the silences of existing regions are there in the matched version too. This is
/// evidence apart from the envelope matching that placed the regions, as silences are read from
/// the level alone. Audio with no silences to compare gives no check.
fn silences_recur(
    regions: &[Region],
    current: &Prepared,
    versions: &[VersionCycle<'_>],
) -> Option<SelfCheck> {
    let results: Vec<bool> = regions
        .iter()
        .filter(|region| region.class == RegionClass::Existing && !region.moved)
        .filter_map(|region| {
            let cycle = versions
                .iter()
                .find(|cycle| Some(cycle.id) == region.version)?;
            let shift = region.shift?;
            let found = silences_inside(region, current).into_iter().map(|time| {
                let position = cycle.start + (time - shift - cycle.start).rem_euclid(cycle.period);
                nearest_silence(cycle.data, position, SILENCE_REACH).is_some()
            });
            Some(found.collect::<Vec<bool>>())
        })
        .flatten()
        .collect();
    if results.is_empty() {
        return None;
    }
    let matched = results.iter().filter(|found| **found).count();
    Some(check(
        SILENCE_CHECK,
        1.0,
        matched as f64 / results.len() as f64,
        SILENCE_TOLERANCE,
    ))
}

/// Finds each place a recurring clip plays within `range` of `current`.
pub fn locate_clip(
    current: &Prepared,
    clip: &Prepared,
    range: std::ops::Range<f64>,
    threshold: f32,
) -> Vec<KnownClip> {
    let length = clip.len();
    let bounds = (
        current.index_of(range.start),
        current.index_of(range.end),
        current.len().checked_sub(length),
    );
    let (Some(first), Some(end), Some(limit)) = bounds else {
        return Vec::new();
    };
    let last = end.min(limit);
    if first > last || length == 0 {
        return Vec::new();
    }
    if clip.stats(0, length).1 < MIN_REFERENCE_DEVIATION {
        return Vec::new();
    }
    let mut correlator = Correlator::default();
    let scores = correlator.scores_across(clip, 0..length, current, first..last + 1);
    clusters(&scores, threshold)
        .map(|offset| {
            let start = current.time_of(first + offset);
            KnownClip {
                start,
                end: start + length as f64 / current.rate,
            }
        })
        .collect()
}

fn is_inserted(region: &Region) -> bool {
    match region.class {
        RegionClass::Existing => region.moved,
        RegionClass::NoData | RegionClass::Deleted => false,
        RegionClass::Revival | RegionClass::Known | RegionClass::New => true,
    }
}

fn check(name: &str, expected: f64, actual: f64, tolerance: f64) -> SelfCheck {
    SelfCheck {
        name: name.to_string(),
        expected,
        actual,
        tolerance,
        passed: (expected - actual).abs() <= tolerance,
    }
}

/// Finds the best match of each window in a version.
fn match_windows(
    current: &Prepared,
    start: f64,
    period: f64,
    version: &VersionCycle<'_>,
    config: &DiffConfig,
) -> Vec<Found> {
    let length = current.samples(config.window);
    let count = (period / config.step).floor() as usize;
    (0..count)
        .into_par_iter()
        .map_init(Correlator::default, |correlator, index| {
            let time = start + index as f64 * config.step;
            let at = current.index_of(time)?;
            if !current.has_data(at, length)
                || current.stats(at, length).1 < MIN_REFERENCE_DEVIATION
            {
                return None;
            }
            best_in_version(correlator, current, at, length, time, version, config)
        })
        .flatten()
        .collect()
}

/// Returns the stretches of `range` that are not what played `lag` seconds earlier in the same
/// recording. A volume that differed by one of `gains` is no difference.
pub(super) fn stretches_that_differ(
    data: &Prepared,
    range: std::ops::Range<f64>,
    lag: f64,
    gains: &[f64],
) -> Vec<(f64, f64)> {
    let period = range.end - range.start;
    let alignment = Alignment {
        current: data,
        start: range.start,
        period,
        version: VersionCycle {
            id: 0,
            data,
            // A little wider, so that rounding cannot wrap its first moment to its end.
            start: range.start - lag - 1.0,
            period: period + 2.0,
        },
        shift_tolerance: 0.0,
        min_seconds: 0.0,
        max_against: 1.0,
    };
    alignment
        .segments_at(lag, gains)
        .iter()
        .filter(|segment| segment.state == State::Unmatched)
        .map(|segment| (segment.start, segment.end))
        .collect()
}

/// Searches one cycle, extended by a window either side for the windows that span its seam. What
/// lies further on may be another version.
fn best_in_version(
    correlator: &mut Correlator,
    current: &Prepared,
    at: usize,
    length: usize,
    time: f64,
    cycle: &VersionCycle<'_>,
    config: &DiffConfig,
) -> Option<Found> {
    let data = cycle.data;
    let first = data.index_of((cycle.start - config.window).max(data.start_time))?;
    let last = data
        .index_of(cycle.start + cycle.period + config.window)?
        .min(data.len().checked_sub(length)?);
    if first > last {
        return None;
    }
    let scores = correlator.scores_across(current, at..at + length, data, first..last + 1);
    let (offset, score) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    if *score < config.threshold {
        return None;
    }
    let position = data.time_of(first + offset);
    let gain = current.stats(at, length).0 - data.stats(first + offset, length).0;
    Some(Found {
        shift: (time - position).rem_euclid(cycle.period),
        gain,
    })
}

fn circular_distance(a: f64, b: f64, period: f64) -> f64 {
    let difference = (a - b).rem_euclid(period);
    difference.min(period - difference)
}

/// Moves each edge to a silence nearby, as videos change there.
fn snap_edges(regions: &[Region], current: &Prepared, config: &DiffConfig) -> Vec<Region> {
    let mut snapped = regions.to_vec();
    for index in 1..snapped.len() {
        let (before, after) = (snapped[index - 1], snapped[index]);
        let keeps_both = |time: &f64| *time > before.start && *time < after.end;
        let silence = nearest_silence(current, after.start, config.edge_reach);
        if let Some(time) = silence.filter(keeps_both) {
            snapped[index - 1].end = time;
            snapped[index].start = time;
        }
    }
    snapped
}

fn classify(segment: &Segment, version: Option<&VersionCycle<'_>>) -> Region {
    let (start, end) = (segment.start, segment.end);
    let plain = |class| Region {
        class,
        start,
        end,
        shift: None,
        version: None,
        match_start: None,
        moved: false,
    };
    match segment.state {
        State::Matched { shift } => Region {
            shift: Some(shift),
            version: version.map(|cycle| cycle.id),
            ..plain(RegionClass::Existing)
        },
        State::NoData => plain(RegionClass::NoData),
        State::Unmatched => plain(RegionClass::New),
    }
}

fn overlaps_known(start: f64, end: f64, known: &[KnownClip]) -> bool {
    known.iter().any(|clip| {
        let overlap = end.min(clip.end) - start.max(clip.start);
        overlap >= (end - start) / 2.0
    })
}

/// Region edges are good to about this, in seconds, so overlaps up to it still count as in order.
const ORDER_TOLERANCE: f64 = 60.0;

/// Marks existing regions outside the longest stretch that keeps the old order.
fn mark_moved(regions: &[Region], versions: &[VersionCycle<'_>]) -> Vec<Region> {
    let Some(previous) = versions.first() else {
        return regions.to_vec();
    };
    let existing: Vec<usize> = (0..regions.len())
        .filter(|index| regions[*index].class == RegionClass::Existing)
        .collect();
    let old_start = |index: usize| {
        let region = &regions[index];
        (region.start - region.shift.unwrap_or(0.0)).rem_euclid(previous.period)
    };
    let duration = |index: usize| regions[index].end - regions[index].start;
    let mut best: (f64, Vec<usize>) = (0.0, Vec::new());
    for (position, base) in existing.iter().enumerate() {
        let unrolled =
            |index: usize| (old_start(index) - old_start(*base)).rem_euclid(previous.period);
        let candidates = &existing[position..];
        // The heaviest chain ending at each candidate.
        let mut chains: Vec<(f64, Vec<usize>)> = Vec::with_capacity(candidates.len());
        for (at, index) in candidates.iter().enumerate() {
            let longest = (0..at)
                .filter(|earlier| {
                    let previous_end =
                        unrolled(candidates[*earlier]) + duration(candidates[*earlier]);
                    previous_end <= unrolled(*index) + ORDER_TOLERANCE
                })
                .max_by(|a, b| chains[*a].0.total_cmp(&chains[*b].0));
            let (weight, mut chain) =
                longest.map_or((0.0, Vec::new()), |earlier| chains[earlier].clone());
            chain.push(*index);
            chains.push((weight + duration(*index), chain));
        }
        if let Some(heaviest) = chains.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))
            && heaviest.0 > best.0
        {
            best = heaviest;
        }
    }
    regions
        .iter()
        .enumerate()
        .map(|(index, region)| Region {
            moved: region.class == RegionClass::Existing && !best.1.contains(&index),
            ..*region
        })
        .collect()
}

/// Returns how far the shift moved between regions that keep the old order.
fn shift_changes(regions: &[Region], versions: &[VersionCycle<'_>]) -> Vec<f64> {
    let Some(previous) = versions.first() else {
        return Vec::new();
    };
    let shifts: Vec<f64> = regions
        .iter()
        .filter(|region| region.class == RegionClass::Existing && !region.moved)
        .filter_map(|region| region.shift)
        .collect();
    shifts
        .windows(2)
        .map(|pair| {
            let change = (pair[1] - pair[0]).rem_euclid(previous.period);
            if change > previous.period / 2.0 {
                change - previous.period
            } else {
                change
            }
        })
        .collect()
}

/// Times this close are the same time: well under the 0.1 s of a bin.
const ROUNDING_SECONDS: f64 = 0.01;

/// Where a time lies in the cycle that begins at `start`. One a rounding error before the start is
/// at the start, not a period later.
pub fn time_in_cycle(time: f64, start: f64, period: f64) -> f64 {
    let phase = (time - start).rem_euclid(period);
    if period - phase < ROUNDING_SECONDS {
        start
    } else {
        start + phase
    }
}

/// Returns what the previous cycle held that no existing region accounts for, in the time of that
/// cycle.
fn deleted_regions(
    regions: &[Region],
    versions: &[VersionCycle<'_>],
    config: &DiffConfig,
) -> Vec<Region> {
    let Some(previous) = versions.first() else {
        return Vec::new();
    };
    let mut covered: Vec<(f64, f64)> = regions
        .iter()
        .filter(|region| region.class == RegionClass::Existing && !region.moved)
        .filter_map(|region| {
            let start = (region.start - region.shift?).rem_euclid(previous.period);
            Some((start, start + region.end - region.start))
        })
        .collect();
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(first) = covered.first().copied() else {
        return Vec::new();
    };
    let mut reach = first.1;
    let mut holes = Vec::new();
    for (start, end) in covered.iter().copied().skip(1) {
        if start > reach {
            holes.push((reach, start));
        }
        reach = reach.max(end);
    }
    if first.0 + previous.period > reach {
        holes.push((reach, first.0 + previous.period));
    }
    let min_seconds = if regions.iter().any(is_inserted) {
        config.min_deleted_seconds
    } else {
        config.min_deleted_alone_seconds
    };
    holes
        .into_iter()
        .filter(|(start, end)| end - start >= min_seconds)
        .map(|(phase, end)| {
            (
                time_in_cycle(phase, previous.start, previous.period),
                end - phase,
            )
        })
        .map(|(start, seconds)| Region {
            class: RegionClass::Deleted,
            start,
            end: start + seconds,
            shift: None,
            version: Some(previous.id),
            match_start: None,
            moved: false,
        })
        .collect()
}

#[cfg(test)]
mod tests;
