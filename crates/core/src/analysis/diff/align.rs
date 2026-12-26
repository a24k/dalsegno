//! Cutting the cycle into stretches that each play at one shift, or at none.
//!
//! A window long enough to search with hides short changes and blurs every edge. So the search
//! only votes on which shifts occur at all. Each second of the cycle is then compared at those
//! shifts, which takes far less evidence than a search, and the path through them that explains
//! the audio best with the fewest switches gives the stretches.

use super::super::ncc::MIN_REFERENCE_DEVIATION;
use super::super::series::Prepared;
use super::{Found, VersionCycle, circular_distance};
use rayon::prelude::*;

/// Seconds between the points of the path.
const HOP: f64 = 1.0;
/// Audio compared at each point, in seconds.
const BLOCK: f64 = 5.0;
/// How far a block may lie from where its shift puts it, in bins of the envelope. Bins differ by
/// up to one, and a measured period can be a few tenths of a second off.
const NUDGE: isize = 5;
/// Votes closer than this are for one shift, in seconds.
const VOTE_REACH: f64 = 0.3;
/// Votes closer than this are for one difference of level, in the logarithm of the amplitude.
const GAIN_REACH: f64 = 0.15;
/// Votes that make a shift or a level worth comparing.
const MIN_VOTES: usize = 3;

/// The evidence that two blocks are the same audio, as log odds: `BASE`, plus `RATIO` for each
/// unit of their difference relative to that of unrelated audio, plus `LEVEL` for each unit of
/// the logarithm of their difference. Fitted on recorded audio, a cycle apart and at random, with the base raised by 2
/// as flat audio is the hardest to know again.
const BASE: f64 = 16.9;
const RATIO: f64 = -37.5;
const LEVEL: f64 = -6.2;
/// The fit separates its own audio almost fully, so its odds are toned down and held to limits.
/// No single block then outweighs its neighbours.
const TONE: f64 = 0.25;
const MAX_AGAINST: f64 = 4.0;
/// Repeated material often matches its other plays a little better, as the bins happen to line
/// up. Past this, better says no more, and the audio stays with the shift around it.
const MAX_FOR: f64 = 1.0;
/// Smallest differences told apart. Recordings of the same audio differ by about this much.
const MIN_DIFFERENCE: f64 = 0.02;
const MIN_SPREAD: f64 = 0.04;
/// Mean absolute difference as a share of the root mean square one, for level that varies freely.
const MEAN_TO_SPREAD: f64 = 0.8;
/// Two blocks too flat to correlate are the same when their levels are this close.
const MAX_FLAT_DIFFERENCE: f64 = 0.35;

/// Evidence for a stretch with no data. Below that of matching audio, so silence inside a video
/// stays with the video.
const NO_DATA: f64 = 0.5;
/// Evidence that entering or leaving a shift must overcome. A replacement shorter than about 15
/// seconds stays part of the audio around it.
const SWITCH: f64 = 6.0;
/// The same for a stretch with no data.
const NO_DATA_SWITCH: f64 = 2.0;
/// Unmatched audio shorter than this between two other stretches is no change, in seconds.
const MIN_UNMATCHED: f64 = 10.0;
/// Lost for each older version passed over, so audio in several versions goes to the latest.
const OLDER: f64 = 0.05;

/// What a stretch of the cycle is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum State {
    /// Silence or a recording gap.
    NoData,
    /// At none of the shifts.
    Unmatched,
    /// At one shift of one version.
    Matched { version: usize, shift: f64 },
}

/// A stretch of the cycle, in stream time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Segment {
    pub(super) state: State,
    pub(super) start: f64,
    pub(super) end: f64,
}

/// A shift worth comparing, and how much louder the cycle is than the version there.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    version: usize,
    shift: f64,
    gain: f64,
}

/// The cycle to cut up.
pub(super) struct Alignment<'a> {
    pub(super) current: &'a Prepared,
    pub(super) start: f64,
    pub(super) period: f64,
    pub(super) versions: &'a [VersionCycle<'a>],
    /// Shifts this close are one stretch, in seconds.
    pub(super) shift_tolerance: f64,
    /// A shift that holds for less than this in all is repeated material, in seconds.
    pub(super) min_seconds: f64,
}

impl Alignment<'_> {
    /// Cuts the cycle into stretches that cover it, from the windows a search matched.
    pub(super) fn segments(&self, votes: &[Found]) -> Vec<Segment> {
        self.cut(self.candidates(votes))
    }

    /// Cuts the cycle at one known shift of the first version.
    pub(super) fn segments_at(&self, shift: f64, gains: &[f64]) -> Vec<Segment> {
        let at = |gain: &f64| Candidate {
            version: 0,
            shift,
            gain: *gain,
        };
        self.cut(gains.iter().map(at).collect())
    }

    fn cut(&self, mut candidates: Vec<Candidate>) -> Vec<Segment> {
        let mut evidence: Vec<Vec<f64>> = candidates
            .par_iter()
            .map(|candidate| self.evidence(candidate))
            .collect();
        let without_data = self.evidence_of_no_data();
        loop {
            let path = best_path(&candidates, &evidence, &without_data);
            let lasting = self.lasting(&candidates, &path);
            if lasting.iter().all(|lasts| *lasts) {
                return without_slivers(&self.joined(&candidates, &path));
            }
            candidates = kept(candidates, &lasting);
            evidence = kept(evidence, &lasting);
        }
    }

    /// Gathers the votes into shifts, the most voted for first.
    fn candidates(&self, votes: &[Found]) -> Vec<Candidate> {
        let mut candidates = Vec::new();
        for (version, cycle) in self.versions.iter().enumerate() {
            let mut left: Vec<&Found> = votes
                .iter()
                .filter(|vote| vote.version == version)
                .collect();
            let gains = common_gains(&left);
            let near = |a: f64, b: f64| circular_distance(a, b, cycle.period) <= VOTE_REACH;
            loop {
                let count =
                    |vote: &Found| left.iter().filter(|v| near(v.shift, vote.shift)).count();
                let Some((votes, shift)) = left
                    .iter()
                    .map(|vote| (count(vote), vote.shift))
                    .max_by_key(|(votes, _)| *votes)
                else {
                    break;
                };
                if votes < MIN_VOTES {
                    break;
                }
                candidates.extend(gains.iter().map(|gain| Candidate {
                    version,
                    shift,
                    gain: *gain,
                }));
                left.retain(|vote| !near(vote.shift, shift));
            }
        }
        candidates
    }

    fn points(&self) -> usize {
        ((self.period / HOP).ceil() as usize).max(1)
    }

    /// Where the block of a point starts. Blocks at the ends of the cycle stay inside it.
    fn block(&self, point: usize) -> f64 {
        let last = self.start + (self.period - BLOCK).max(0.0);
        (self.start + (point as f64 + 0.5) * HOP - BLOCK / 2.0).clamp(self.start, last)
    }

    /// The evidence at each point that the cycle plays at a shift.
    fn evidence(&self, candidate: &Candidate) -> Vec<f64> {
        let cycle = &self.versions[candidate.version];
        let older = candidate.version as f64 * OLDER;
        (0..self.points())
            .map(|point| {
                let time = self.block(point);
                let from_start = (time - candidate.shift - cycle.start).rem_euclid(cycle.period);
                self.log_odds(time, cycle, cycle.start + from_start, candidate.gain) - older
            })
            .collect()
    }

    fn log_odds(&self, time: f64, cycle: &VersionCycle<'_>, earlier: f64, gain: f64) -> f64 {
        let (current, data) = (self.current, cycle.data);
        let length = current.samples(BLOCK);
        let Some(a) = current.index_of(time) else {
            return 0.0;
        };
        if !current.has_data(a, length) {
            // A gap may hide anything, so whatever plays around it goes on.
            return NO_DATA;
        }
        // The seam of the version may lie at the end of what is recorded.
        let whole = |at: &usize| at + length + NUDGE as usize <= data.len();
        let position = data
            .index_of(earlier)
            .filter(whole)
            .or_else(|| data.index_of(earlier - cycle.period));
        let Some(b) = position.filter(|at| whole(at) && data.has_data(*at, length)) else {
            return 0.0;
        };
        let (mean_a, deviation_a) = current.stats(a, length);
        let block = &current.filled[a..a + length];
        let difference_at = |b: usize| {
            let pairs = block.iter().zip(&data.filled[b..b + length]);
            pairs.map(|(x, y)| (x - y - gain).abs()).sum::<f64>() / length as f64
        };
        let Some((difference, b)) = (-NUDGE..=NUDGE)
            .filter_map(|nudge| b.checked_add_signed(nudge))
            .map(|b| (difference_at(b), b))
            .min_by(|x, y| x.0.total_cmp(&y.0))
        else {
            return 0.0;
        };
        let (mean_b, deviation_b) = data.stats(b, length);
        if deviation_a < MIN_REFERENCE_DEVIATION && deviation_b < MIN_REFERENCE_DEVIATION {
            // Silence takes no gain.
            let is_same = (mean_a - mean_b).abs().min(difference) <= MAX_FLAT_DIFFERENCE;
            return if is_same { MAX_FOR } else { -MAX_AGAINST };
        }
        let level = mean_a - mean_b - gain;
        let unrelated = (deviation_a.powi(2) + deviation_b.powi(2) + level.powi(2)).sqrt();
        let ratio = difference / (MEAN_TO_SPREAD * unrelated).max(MIN_SPREAD);
        let odds = BASE + RATIO * ratio + LEVEL * difference.max(MIN_DIFFERENCE).ln();
        (odds * TONE).clamp(-MAX_AGAINST, MAX_FOR)
    }

    fn evidence_of_no_data(&self) -> Vec<f64> {
        let length = self.current.samples(BLOCK);
        (0..self.points())
            .map(|point| {
                let has_data = self.current.index_of(self.block(point)).is_some_and(|at| {
                    self.current.has_data(at, length)
                        && self.current.stats(at, length).1 >= MIN_REFERENCE_DEVIATION
                });
                if has_data { -MAX_AGAINST } else { NO_DATA }
            })
            .collect()
    }

    /// Whether each shift holds long enough in all, counted with the shifts beside it. One the
    /// path never takes does not.
    fn lasting(&self, candidates: &[Candidate], path: &[Step]) -> Vec<bool> {
        let seconds = |index: usize| {
            path.iter()
                .filter(|step| **step == Step::Candidate(index))
                .count() as f64
                * HOP
        };
        (0..candidates.len())
            .map(|index| {
                let together: f64 = (0..candidates.len())
                    .filter(|other| self.is_one_shift(&candidates[index], &candidates[*other]))
                    .map(seconds)
                    .sum();
                seconds(index) > 0.0 && together >= self.min_seconds
            })
            .collect()
    }

    fn is_one_shift(&self, a: &Candidate, b: &Candidate) -> bool {
        a.version == b.version
            && circular_distance(a.shift, b.shift, self.versions[a.version].period)
                <= self.shift_tolerance
    }

    /// Joins the points of a path into stretches. Shifts within the tolerance are one stretch, at
    /// the shift that holds longest.
    fn joined(&self, candidates: &[Candidate], path: &[Step]) -> Vec<Segment> {
        let joins = |a: Step, b: Step| match (a, b) {
            (Step::Candidate(a), Step::Candidate(b)) => {
                self.is_one_shift(&candidates[a], &candidates[b])
            }
            _ => a == b,
        };
        let end = self.start + self.period;
        let mut point = 0;
        path.chunk_by(|a, b| joins(*a, *b))
            .map(|steps| {
                let start = self.start + point as f64 * HOP;
                point += steps.len();
                let held = |step: Step| steps.iter().filter(|other| **other == step).count();
                let longest = steps.iter().copied().max_by_key(|step| held(*step));
                let state = match longest {
                    Some(Step::Candidate(index)) => State::Matched {
                        version: candidates[index].version,
                        shift: candidates[index].shift,
                    },
                    Some(Step::NoData) => State::NoData,
                    Some(Step::Unmatched) | None => State::Unmatched,
                };
                Segment {
                    state,
                    start,
                    end: (self.start + point as f64 * HOP).min(end),
                }
            })
            .collect()
    }
}

/// Returns the items that are marked to keep.
fn kept<T>(items: Vec<T>, keep: &[bool]) -> Vec<T> {
    items
        .into_iter()
        .zip(keep)
        .filter_map(|(item, keep)| keep.then_some(item))
        .collect()
}

/// Gathers the votes into differences of level, the most voted for first. The volume can change
/// within a version, so a shift is compared at each of them.
fn common_gains(votes: &[&Found]) -> Vec<f64> {
    let mut left: Vec<f64> = votes.iter().map(|vote| vote.gain).collect();
    let mut gains = Vec::new();
    loop {
        let near = |gain: f64| move |other: &f64| (other - gain).abs() <= GAIN_REACH;
        let count = |gain: f64| left.iter().copied().filter(near(gain)).count();
        let Some((votes, gain)) = left
            .iter()
            .map(|gain| (count(*gain), *gain))
            .max_by_key(|(votes, _)| *votes)
        else {
            return gains;
        };
        if votes < MIN_VOTES {
            return gains;
        }
        gains.push(gain);
        left.retain(|other| !near(gain)(other));
    }
}

/// Shares out unmatched stretches too short to be a change, which are blocks across an edge.
fn without_slivers(segments: &[Segment]) -> Vec<Segment> {
    let is_sliver = |segment: &Segment| {
        segment.state == State::Unmatched && segment.end - segment.start < MIN_UNMATCHED
    };
    let mut kept: Vec<Segment> = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        let is_between = index > 0 && index + 1 < segments.len();
        if is_between && is_sliver(segment) {
            continue;
        }
        let mut segment = *segment;
        if let Some(last) = kept.last_mut() {
            let middle = (last.end + segment.start) / 2.0;
            last.end = middle;
            segment.start = middle;
        }
        kept.push(segment);
    }
    kept
}

/// One point of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    NoData,
    Unmatched,
    Candidate(usize),
}

/// Finds the path with the most evidence, less what its switches cost (Viterbi).
///
/// Every switch goes through leaving one state and entering another, so the best state to come
/// from is the same for all, and each point takes time in proportion to the states.
fn best_path(candidates: &[Candidate], evidence: &[Vec<f64>], without_data: &[f64]) -> Vec<Step> {
    let states = candidates.len() + 2;
    let step = |state: usize| match state {
        0 => Step::Unmatched,
        1 => Step::NoData,
        _ => Step::Candidate(state - 2),
    };
    let cost = |state: usize| match state {
        0 => 0.0,
        1 => NO_DATA_SWITCH,
        _ => SWITCH,
    };
    // Blocks overlap, so each point only brings its share of one.
    let share = HOP / BLOCK;
    let gain = |state: usize, point: usize| {
        share
            * match state {
                0 => 0.0,
                1 => without_data[point],
                _ => evidence[state - 2][point],
            }
    };
    let mut scores: Vec<f64> = (0..states).map(|state| gain(state, 0)).collect();
    let mut origins: Vec<Vec<usize>> = Vec::with_capacity(without_data.len());
    for point in 1..without_data.len() {
        let (from, best) = (0..states)
            .map(|state| (state, scores[state] - cost(state)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, 0.0));
        let mut origin = Vec::with_capacity(states);
        for (state, score) in scores.iter_mut().enumerate() {
            let switched = best - cost(state);
            if switched > *score {
                *score = switched;
                origin.push(from);
            } else {
                origin.push(state);
            }
            *score += gain(state, point);
        }
        origins.push(origin);
    }
    let mut state = (0..states)
        .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
        .unwrap_or(0);
    let mut path = vec![step(state)];
    for origin in origins.iter().rev() {
        state = origin[state];
        path.push(step(state));
    }
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use super::super::super::synthetic::{content, prepared};
    use super::*;

    const PERIOD: f64 = 2_000.0;

    /// Aligns a cycle with the old one, at the shifts and levels given as votes.
    fn segments(old: &[f32], new: &[f32], votes: &[(f64, f64)]) -> Vec<Segment> {
        let (data, current) = (
            prepared(&[old, old].concat()),
            prepared(&[new, new].concat()),
        );
        let versions = [VersionCycle {
            id: 1,
            data: &data,
            start: 0.0,
            period: old.len() as f64 / 10.0,
        }];
        let votes: Vec<Found> = votes
            .iter()
            .flat_map(|(shift, gain)| {
                [Found {
                    version: 0,
                    shift: *shift,
                    gain: *gain,
                }; MIN_VOTES]
            })
            .collect();
        Alignment {
            current: &current,
            start: 0.0,
            period: new.len() as f64 / 10.0,
            versions: &versions,
            shift_tolerance: 3.0,
            min_seconds: 300.0,
        }
        .segments(&votes)
    }

    fn assert_edges(segments: &[Segment], expected: &[f64]) {
        let edges: Vec<f64> = segments.iter().map(|segment| segment.end).collect();
        assert_eq!(edges.len(), expected.len(), "{segments:?}");
        for (edge, expected) in edges.iter().zip(expected) {
            assert!((edge - expected).abs() <= 3.0, "{segments:?}");
        }
    }

    #[test]
    fn a_short_replacement_has_edges_of_a_few_seconds() {
        let old = content(1, PERIOD);
        let new = [&old[..8_000], &content(2, 30.0), &old[8_300..]].concat();

        let segments = segments(&old, &new, &[(0.0, 0.0)]);

        assert_edges(&segments, &[800.0, 830.0, PERIOD]);
        assert_eq!(segments[1].state, State::Unmatched);
    }

    #[test]
    fn a_few_seconds_that_differ_are_no_change() {
        let old = content(3, PERIOD);
        let new = [&old[..8_000], &content(4, 6.0), &old[8_060..]].concat();

        assert_edges(&segments(&old, &new, &[(0.0, 0.0)]), &[PERIOD]);
    }

    #[test]
    fn a_change_of_volume_inside_a_version_is_no_change_of_audio() {
        let old = content(5, PERIOD);
        let louder = old[8_000..].iter().map(|value| value + 0.35);
        let new: Vec<f32> = old[..8_000].iter().copied().chain(louder).collect();

        let segments = segments(&old, &new, &[(0.0, 0.0), (0.0, 0.35)]);

        assert_edges(&segments, &[PERIOD]);
    }

    #[test]
    fn too_few_votes_make_no_level() {
        let vote = |gain| Found {
            version: 0,
            shift: 0.0,
            gain,
        };
        let votes = [0.0, 0.01, 0.02, 0.5].map(vote);

        assert_eq!(common_gains(&votes.iter().collect::<Vec<_>>()).len(), 1);
    }

    #[test]
    fn a_gap_in_the_recording_stays_with_the_audio_around_it() {
        let old = content(6, PERIOD);
        let mut new = old.clone();
        new[8_000..8_300].fill(f32::NAN);

        assert_edges(&segments(&old, &new, &[(0.0, 0.0)]), &[PERIOD]);
    }

    #[test]
    fn a_sliver_between_two_stretches_is_shared_out() {
        let segment = |state, start, end| Segment { state, start, end };
        let matched = |shift| State::Matched { version: 0, shift };

        let kept = without_slivers(&[
            segment(matched(0.0), 0.0, 100.0),
            segment(State::Unmatched, 100.0, 104.0),
            segment(matched(50.0), 104.0, 200.0),
        ]);

        assert_eq!(
            kept,
            [
                segment(matched(0.0), 0.0, 102.0),
                segment(matched(50.0), 102.0, 200.0),
            ]
        );
    }

    #[test]
    fn no_votes_leave_everything_unmatched() {
        let segments = segments(&content(7, 400.0), &content(8, 400.0), &[]);

        assert_edges(&segments, &[400.0]);
        assert_eq!(segments[0].state, State::Unmatched);
    }
}
