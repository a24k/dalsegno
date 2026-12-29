//! Boundary candidates from black and silence detection (FR-E2, FR-E3, FR-E4).
//!
//! The tool proposes and a person decides (G3), so candidates are ranked and none is chosen.

use serde::{Deserialize, Serialize};

/// How far before a black or silent stretch a keyframe still counts for it, in seconds.
const KEYFRAME_LEAD_SECONDS: f64 = 5.0;
/// Black in two cycles counts as the same when the differences agree to this, in seconds.
const PAIR_TOLERANCE_SECONDS: f64 = 0.05;
/// How far from the expected period a pair of blacks may lie, in seconds.
const PERIOD_SEARCH_SECONDS: f64 = 5.0;
/// How long before the sound returns an end sits, in seconds. By then the next video has begun,
/// and not one frame of it may get in.
const RETURN_LEAD_SECONDS: f64 = 0.1;
/// How long before the picture returns from black an end sits, in seconds. ffmpeg gives the time of
/// the first frame that is not black, rounded to a millisecond, and that frame may not get in.
const BLACK_END_LEAD_SECONDS: f64 = 0.01;
/// A silence ending this close to the end of the audio ran off it, in seconds. Audio and video
/// end tens of milliseconds apart.
const END_OF_AUDIO_MARGIN_SECONDS: f64 = 0.25;
/// Ends closer than this are one place, in seconds: well under a frame.
const SAME_END_SECONDS: f64 = 0.001;

/// A stretch of a detector's output.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    /// Start, in seconds.
    pub start: f64,
    /// End, in seconds.
    pub end: f64,
}

impl Interval {
    fn overlap(&self, other: &Self) -> Option<Self> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start < end).then_some(Self { start, end })
    }

    fn span(&self, other: &Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// Reads ffmpeg's `blackdetect` log.
pub fn parse_black(log: &str) -> Vec<Interval> {
    log.lines()
        .filter_map(|line| {
            let start = number_after(line, "black_start:")?;
            let end = number_after(line, "black_end:")?;
            Some(Interval { start, end })
        })
        .collect()
}

/// Reads ffmpeg's `silencedetect` log. Silence still running at `end_of_file` ends there.
pub fn parse_silence(log: &str, end_of_file: f64) -> Vec<Interval> {
    let mut intervals = Vec::new();
    let mut open = None;
    for line in log.lines() {
        if let Some(start) = number_after(line, "silence_start:") {
            open = Some(start);
        } else if let (Some(start), Some(end)) = (open, number_after(line, "silence_end:")) {
            intervals.push(Interval { start, end });
            open = None;
        }
    }
    if let Some(start) = open {
        intervals.push(Interval {
            start,
            end: end_of_file,
        });
    }
    intervals
}

fn number_after(line: &str, key: &str) -> Option<f64> {
    let (_, rest) = line.split_once(key)?;
    let value = rest.split_whitespace().next()?;
    value.parse().ok().filter(|number: &f64| number.is_finite())
}

/// What a candidate rests on. Black or silence alone is often part of a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// Black and silence overlap.
    Both,
    /// Only black.
    BlackOnly,
    /// Only silence.
    SilenceOnly,
    /// Only the comparison of the versions, for the end of a region.
    Comparison,
}

/// A fragment start, which is a keyframe (D-06).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// Fragment number.
    pub sq: u64,
    /// Stream time.
    pub time: f64,
}

/// A place a cut can start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StartCandidate {
    /// The keyframe to start from.
    pub keyframe: Keyframe,
    /// What it rests on.
    pub evidence: Evidence,
    /// The stretch it belongs to.
    pub interval: Interval,
}

/// What happens at an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndEdge {
    /// The sound stops, which is the end of most pieces.
    SoundStops,
    /// The sound returns, for a piece that closes in silence, such as on a closing card.
    SoundReturns,
    /// The picture turns black while there is sound.
    BlackBegins,
    /// The picture returns from black while there is sound.
    BlackEnds,
    /// A region of the change ends.
    RegionEnds,
}

/// A place a cut can end, which may be any frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EndCandidate {
    /// Stream time.
    pub time: f64,
    /// What happens there.
    pub edge: EndEdge,
    /// What it rests on.
    pub evidence: Evidence,
}

/// Sorts stretches by evidence, then by time, with overlaps first.
fn ranked(black: &[Interval], silence: &[Interval]) -> Vec<(Interval, Evidence)> {
    let overlaps: Vec<Interval> = black
        .iter()
        .flat_map(|b| silence.iter().filter_map(|s| b.overlap(s)))
        .collect();
    let is_free = |interval: &Interval| !overlaps.iter().any(|o| o.overlap(interval).is_some());
    let mut all: Vec<(Interval, Evidence)> = overlaps
        .iter()
        .map(|interval| (*interval, Evidence::Both))
        .chain(
            black
                .iter()
                .filter(|interval| is_free(interval))
                .map(|interval| (*interval, Evidence::BlackOnly)),
        )
        .chain(
            silence
                .iter()
                .filter(|interval| is_free(interval))
                .map(|interval| (*interval, Evidence::SilenceOnly)),
        )
        .collect();
    all.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.start.total_cmp(&b.0.start)));
    all
}

/// Keeps the first of the candidates that `is_same` joins, which ranks highest, and lets `join`
/// fold the later ones into it.
fn merged<T: Copy>(
    candidates: impl IntoIterator<Item = T>,
    is_same: impl Fn(&T, &T) -> bool,
    join: impl Fn(T, T) -> T,
) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    for candidate in candidates {
        match kept.iter_mut().find(|other| is_same(other, &candidate)) {
            Some(other) => *other = join(*other, candidate),
            None => kept.push(candidate),
        }
    }
    kept
}

/// Offers the keyframes inside each stretch, or the last one just before it. A keyframe that
/// several stretches lead to is offered once, with the strongest evidence and the span of all
/// of them, as a long quiet stretch is often reported as many short ones.
pub fn start_candidates(
    black: &[Interval],
    silence: &[Interval],
    keyframes: &[Keyframe],
) -> Vec<StartCandidate> {
    let all = ranked(black, silence)
        .into_iter()
        .flat_map(|(interval, evidence)| {
            let inside: Vec<Keyframe> = keyframes
                .iter()
                .filter(|frame| (interval.start..=interval.end).contains(&frame.time))
                .copied()
                .collect();
            let chosen = if inside.is_empty() {
                keyframes
                    .iter()
                    .rev()
                    .find(|frame| {
                        frame.time < interval.start
                            && interval.start - frame.time <= KEYFRAME_LEAD_SECONDS
                    })
                    .copied()
                    .into_iter()
                    .collect()
            } else {
                inside
            };
            chosen.into_iter().map(move |keyframe| StartCandidate {
                keyframe,
                evidence,
                interval,
            })
        });
    merged(
        all,
        |a, b| a.keyframe.sq == b.keyframe.sq,
        |kept, other| StartCandidate {
            interval: kept.interval.span(&other.interval),
            ..kept
        },
    )
}

/// Where an end ranks: a silence first, black without one last, as it is often part of a song and
/// comes in numbers. The region's end is one row between them.
fn end_rank(evidence: Evidence) -> u8 {
    match evidence {
        Evidence::Both => 0,
        Evidence::SilenceOnly => 1,
        Evidence::Comparison => 2,
        Evidence::BlackOnly => 3,
    }
}

/// Offers both edges of each silence, as only a person can tell whether what stays on screen in
/// silence still belongs to the piece. Silence cut off at `end_of_audio` never returned. Pieces
/// can also meet with no silence between them, so the `region_ends` and both edges of each black
/// without a silence follow.
pub fn end_candidates(
    black: &[Interval],
    silence: &[Interval],
    region_ends: &[f64],
    end_of_audio: f64,
) -> Vec<EndCandidate> {
    let at_silences = silence.iter().flat_map(|interval| {
        let evidence = if black.iter().any(|b| b.overlap(interval).is_some()) {
            Evidence::Both
        } else {
            Evidence::SilenceOnly
        };
        let stops = EndCandidate {
            time: interval.start,
            edge: EndEdge::SoundStops,
            evidence,
        };
        let has_returned = interval.end < end_of_audio - END_OF_AUDIO_MARGIN_SECONDS;
        let returns = has_returned.then_some(EndCandidate {
            time: (interval.end - RETURN_LEAD_SECONDS).max(interval.start),
            edge: EndEdge::SoundReturns,
            evidence,
        });
        std::iter::once(stops).chain(returns)
    });
    let at_regions = region_ends.iter().map(|time| EndCandidate {
        time: *time,
        edge: EndEdge::RegionEnds,
        evidence: Evidence::Comparison,
    });
    let at_blacks = black
        .iter()
        .filter(|b| !silence.iter().any(|s| s.overlap(b).is_some()))
        .flat_map(|b| {
            let end = |time, edge| EndCandidate {
                time,
                edge,
                evidence: Evidence::BlackOnly,
            };
            [
                end(b.start, EndEdge::BlackBegins),
                end(
                    (b.end - BLACK_END_LEAD_SECONDS).max(b.start),
                    EndEdge::BlackEnds,
                ),
            ]
        });
    let mut all: Vec<EndCandidate> = at_silences.chain(at_regions).chain(at_blacks).collect();
    all.sort_by(|a, b| {
        end_rank(a.evidence)
            .cmp(&end_rank(b.evidence))
            .then(a.time.total_cmp(&b.time))
    });
    merged(
        all,
        |a, b| (a.time - b.time).abs() < SAME_END_SECONDS,
        |kept, _| kept,
    )
}

/// The period from black at a boundary and one cycle later.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RefinedPeriod {
    /// Period, in seconds.
    pub period: f64,
    /// How many pairs of edges agree. One stretch of black gives two.
    pub agreeing: usize,
}

/// Finds the difference that most edges of black agree on, near `expected`.
pub fn refine_period(
    first: &[Interval],
    later: &[Interval],
    expected: f64,
) -> Option<RefinedPeriod> {
    let edges = |intervals: &[Interval]| -> Vec<f64> {
        intervals.iter().flat_map(|i| [i.start, i.end]).collect()
    };
    let (from, to) = (edges(first), edges(later));
    let differences: Vec<f64> = from
        .iter()
        .flat_map(|a| to.iter().map(move |b| b - a))
        .filter(|difference| (difference - expected).abs() <= PERIOD_SEARCH_SECONDS)
        .collect();
    let agreeing_with = |value: f64| -> Vec<f64> {
        differences
            .iter()
            .copied()
            .filter(|other| (other - value).abs() <= PAIR_TOLERANCE_SECONDS)
            .collect()
    };
    let best = differences
        .iter()
        .map(|value| agreeing_with(*value))
        .max_by_key(Vec::len)?;
    Some(RefinedPeriod {
        period: best.iter().sum::<f64>() / best.len() as f64,
        agreeing: best.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interval(start: f64, end: f64) -> Interval {
        Interval { start, end }
    }

    fn keyframes() -> Vec<Keyframe> {
        (0..10)
            .map(|index| Keyframe {
                sq: 100 + index,
                time: 5.0 * index as f64,
            })
            .collect()
    }

    #[test]
    fn black_lines_are_read() {
        let log = "[blackdetect @ 0x1] black_start:166.633 black_end:167.2 black_duration:0.567\n\
                   frame= 12 fps=0\n";

        assert_eq!(parse_black(log), [interval(166.633, 167.2)]);
    }

    #[test]
    fn silence_lines_are_read() {
        let log = "[silencedetect @ 0x1] silence_start: 200.72\n\
                   [silencedetect @ 0x1] silence_end: 201.76 | silence_duration: 1.04\n";

        assert_eq!(parse_silence(log, 300.0), [interval(200.72, 201.76)]);
    }

    #[test]
    fn silence_running_to_the_end_ends_there() {
        let log = "[silencedetect @ 0x1] silence_start: 290\n";

        assert_eq!(parse_silence(log, 300.0), [interval(290.0, 300.0)]);
    }

    #[test]
    fn nonsense_is_ignored() {
        assert_eq!(parse_black("black_start:nan black_end:1"), []);
        assert_eq!(parse_black("black_start:1"), []);
        assert_eq!(parse_silence("silence_end: 4", 9.0), []);
    }

    #[test]
    fn overlaps_rank_above_either_alone() {
        let black = [interval(20.0, 21.0), interval(40.0, 41.0)];
        let silence = [interval(20.5, 22.0), interval(30.0, 31.0)];

        let candidates = start_candidates(&black, &silence, &keyframes());

        let evidence: Vec<Evidence> = candidates.iter().map(|c| c.evidence).collect();
        assert_eq!(
            evidence,
            [Evidence::Both, Evidence::BlackOnly, Evidence::SilenceOnly]
        );
    }

    #[test]
    fn a_keyframe_inside_a_stretch_is_offered() {
        let candidates = start_candidates(&[interval(14.0, 16.0)], &[], &keyframes());

        assert_eq!(candidates[0].keyframe.sq, 103);
    }

    #[test]
    fn every_keyframe_inside_is_offered_for_a_person_to_choose() {
        let candidates = start_candidates(&[interval(9.0, 21.0)], &[], &keyframes());

        let frames: Vec<u64> = candidates.iter().map(|c| c.keyframe.sq).collect();
        assert_eq!(frames, [102, 103, 104]);
    }

    #[test]
    fn the_keyframe_just_before_is_offered_when_none_is_inside() {
        let candidates = start_candidates(&[interval(16.0, 17.0)], &[], &keyframes());

        assert_eq!(candidates[0].keyframe.sq, 103);
    }

    /// A long quiet stretch that the detectors report as many short pieces, all before one
    /// keyframe.
    fn quiet_stretch() -> (Vec<Interval>, Vec<Interval>) {
        let black = (0..14)
            .map(|index| interval(16.0 + 0.2 * f64::from(index), 16.1 + 0.2 * f64::from(index)))
            .collect();
        let silence = vec![interval(16.05, 16.15), interval(17.0, 18.5)];
        (black, silence)
    }

    #[test]
    fn a_keyframe_shared_by_many_short_stretches_is_offered_once() {
        let (black, silence) = quiet_stretch();

        let candidates = start_candidates(&black, &silence, &keyframes());

        let frames: Vec<u64> = candidates.iter().map(|c| c.keyframe.sq).collect();
        assert_eq!(frames, [103]);
    }

    #[test]
    fn a_merged_start_keeps_the_strongest_evidence_and_the_whole_span() {
        let (black, silence) = quiet_stretch();

        let candidates = start_candidates(&black, &silence, &keyframes());

        let last_black = black.last().unwrap().end;
        assert_eq!(candidates[0].evidence, Evidence::Both);
        assert_eq!(candidates[0].interval, interval(16.05, last_black));
    }

    #[test]
    fn starts_on_different_keyframes_stay_apart() {
        let black = [interval(9.0, 11.0), interval(14.0, 16.0)];

        let candidates = start_candidates(&black, &[], &keyframes());

        let frames: Vec<u64> = candidates.iter().map(|c| c.keyframe.sq).collect();
        assert_eq!(frames, [102, 103]);
    }

    #[test]
    fn ends_at_the_same_time_are_offered_once_with_the_strongest_evidence() {
        let silence = [interval(10.0, 11.0), interval(10.0, 10.15)];
        let black = [interval(10.2, 10.4)];

        let candidates = end_candidates(&black, &silence, &[], 60.0);

        let stops: Vec<&EndCandidate> = candidates
            .iter()
            .filter(|c| c.edge == EndEdge::SoundStops)
            .collect();
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].evidence, Evidence::Both);
        assert_eq!(candidates.len(), 3);
    }

    #[test]
    fn a_keyframe_far_before_is_not_offered() {
        let far = [Keyframe { sq: 1, time: 0.0 }];

        assert_eq!(start_candidates(&[interval(16.0, 17.0)], &[], &far), []);
    }

    #[test]
    fn ends_are_where_the_sound_stops_and_where_it_returns() {
        let silence = [interval(10.0, 11.0), interval(30.0, 31.0)];
        let black = [interval(30.5, 32.0)];

        let ends = end_candidates(&black, &silence, &[], 60.0);

        let end = |time, edge, evidence| EndCandidate {
            time,
            edge,
            evidence,
        };
        assert_eq!(
            ends,
            [
                end(30.0, EndEdge::SoundStops, Evidence::Both),
                end(
                    31.0 - RETURN_LEAD_SECONDS,
                    EndEdge::SoundReturns,
                    Evidence::Both
                ),
                end(10.0, EndEdge::SoundStops, Evidence::SilenceOnly),
                end(
                    11.0 - RETURN_LEAD_SECONDS,
                    EndEdge::SoundReturns,
                    Evidence::SilenceOnly
                ),
            ]
        );
    }

    // ffmpeg can report the end of a silence at the end of the audio, which ends a little before
    // the video it is measured against.
    #[test]
    fn silence_reported_as_ending_at_the_end_of_the_audio_does_not_return() {
        let ends = end_candidates(&[], &[interval(50.0, 59.98)], &[], 60.0);

        let times: Vec<f64> = ends.iter().map(|end| end.time).collect();
        assert_eq!(times, [50.0]);
    }

    #[test]
    fn an_end_stays_inside_a_very_short_silence() {
        let ends = end_candidates(&[], &[interval(10.0, 10.05)], &[], 60.0);

        assert!(ends.iter().all(|end| end.time >= 10.0));
    }

    // A closing card can stay on screen in silence, so the sound stops long before the piece ends.
    #[test]
    fn the_end_of_a_silent_closing_card_is_offered() {
        let ends = end_candidates(&[], &[interval(22.5, 40.1)], &[], 60.0);

        assert!(
            ends.iter()
                .any(|end| end.time == 40.1 - RETURN_LEAD_SECONDS)
        );
    }

    #[test]
    fn silence_cut_off_by_the_end_of_the_audio_does_not_return() {
        let ends = end_candidates(&[], &[interval(50.0, 60.0)], &[], 60.0);

        let times: Vec<f64> = ends.iter().map(|end| end.time).collect();
        assert_eq!(times, [50.0]);
    }

    fn end_times(ends: &[EndCandidate]) -> Vec<(f64, EndEdge)> {
        ends.iter().map(|end| (end.time, end.edge)).collect()
    }

    #[test]
    fn black_with_no_silence_offers_both_its_edges() {
        let ends = end_candidates(&[interval(20.0, 21.0)], &[], &[], 60.0);

        assert_eq!(
            end_times(&ends),
            [
                (20.0, EndEdge::BlackBegins),
                (21.0 - BLACK_END_LEAD_SECONDS, EndEdge::BlackEnds)
            ]
        );
        assert!(ends.iter().all(|end| end.evidence == Evidence::BlackOnly));
    }

    #[test]
    fn black_over_a_silence_offers_only_the_edges_of_the_silence() {
        let ends = end_candidates(&[interval(20.0, 21.0)], &[interval(20.5, 22.0)], &[], 60.0);

        assert_eq!(
            end_times(&ends),
            [
                (20.5, EndEdge::SoundStops),
                (22.0 - RETURN_LEAD_SECONDS, EndEdge::SoundReturns)
            ]
        );
    }

    #[test]
    fn the_end_of_a_region_is_offered_where_nothing_else_is() {
        let ends = end_candidates(&[], &[], &[30.0], 60.0);

        assert_eq!(end_times(&ends), [(30.0, EndEdge::RegionEnds)]);
        assert_eq!(ends[0].evidence, Evidence::Comparison);
    }

    #[test]
    fn ends_rank_by_silence_then_the_region_then_black_alone() {
        let black = [interval(5.0, 6.0), interval(40.0, 41.0)];
        let silence = [interval(20.0, 20.1), interval(40.5, 40.6)];

        let ends = end_candidates(&black, &silence, &[10.0], 60.0);

        let mut evidence: Vec<Evidence> = ends.iter().map(|end| end.evidence).collect();
        evidence.dedup();
        assert_eq!(
            evidence,
            [
                Evidence::Both,
                Evidence::SilenceOnly,
                Evidence::Comparison,
                Evidence::BlackOnly
            ]
        );
    }

    #[test]
    fn a_region_ending_where_the_sound_stops_is_offered_once() {
        let ends = end_candidates(&[], &[interval(50.0, 60.0)], &[50.0], 60.0);

        assert_eq!(end_times(&ends), [(50.0, EndEdge::SoundStops)]);
    }

    // The worked example from the measured facts: two blacks, 37,649.067 s apart.
    #[test]
    fn the_period_comes_from_equal_differences() {
        let first = [interval(166.633, 170.0), interval(173.866, 175.0)];
        let later = [
            interval(37_815.700, 37_819.067),
            interval(37_822.933, 37_824.067),
        ];

        let refined = refine_period(&first, &later, 37_648.7).unwrap();

        assert!((refined.period - 37_649.067).abs() < 0.001, "{refined:?}");
        assert_eq!(refined.agreeing, 4);
    }

    #[test]
    fn black_nowhere_near_the_period_gives_nothing() {
        let found = refine_period(&[interval(0.0, 1.0)], &[interval(500.0, 501.0)], 100.0);

        assert_eq!(found, None);
    }

    #[test]
    fn no_black_gives_nothing() {
        assert_eq!(refine_period(&[], &[], 100.0), None);
    }
}
