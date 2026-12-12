//! Where a stretch of one version lies in the versions after it.
//!
//! A change's comparison says, for each region of the new version's held cycle, where it starts
//! in the version it matched. Following those matches from one change to the next carries a new
//! region of an old change into the version on air, and from there into its latest cycle.

/// Edges of a stretch may move this far between comparisons, in seconds.
const EDGE_TOLERANCE_SECONDS: f64 = 3.0;

/// A stretch of stream time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// Start.
    pub start: f64,
    /// End.
    pub end: f64,
}

impl Span {
    fn length(self) -> f64 {
        self.end - self.start
    }
}

/// A region of a later comparison, in the later version's held cycle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchedRegion {
    /// Start.
    pub start: f64,
    /// End.
    pub end: f64,
    /// The version it matched.
    pub version: Option<i64>,
    /// Where it starts in that version's held cycle.
    pub match_start: Option<f64>,
}

/// One later comparison: the version a stretch is carried from, and the regions of the version
/// that followed it.
#[derive(Debug, Clone, Copy)]
pub struct Step<'a> {
    /// The version the stretch is in.
    pub from_version: i64,
    /// That version's period.
    pub from_period: f64,
    /// The regions of the next version's held cycle.
    pub regions: &'a [MatchedRegion],
}

/// Carries a stretch of a version's held cycle through later comparisons, in order. Gives
/// nothing when a step holds no run of matched regions that the whole stretch lies in, as when
/// something was cut into it or a part of it was removed.
pub fn carry(span: Span, steps: &[Step<'_>]) -> Option<Span> {
    steps.iter().try_fold(span, |span, step| {
        runs(step)
            .iter()
            .find_map(|run| run.carry(span, step.from_period))
    })
}

/// Matched regions that keep one shift against the earlier version, with whatever lies between
/// them, such as a silence that said nothing either way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    start: f64,
    end: f64,
    match_start: f64,
}

impl Run {
    fn shift(self) -> f64 {
        self.start - self.match_start
    }

    /// Where `span` lies in this run, if it lies in it whole, edges to the tolerance.
    fn carry(self, span: Span, period: f64) -> Option<Span> {
        let length = self.end - self.start;
        let offset = (span.start - self.match_start).rem_euclid(period);
        // Just before the run's start, which `rem_euclid` puts a period later.
        let offset = if offset > period - EDGE_TOLERANCE_SECONDS {
            offset - period
        } else {
            offset
        };
        let end_offset = offset + span.length();
        let fits =
            offset >= -EDGE_TOLERANCE_SECONDS && end_offset <= length + EDGE_TOLERANCE_SECONDS;
        fits.then(|| Span {
            start: self.start + offset.clamp(0.0, length),
            end: self.start + end_offset.clamp(0.0, length),
        })
    }
}

fn runs(step: &Step<'_>) -> Vec<Run> {
    let mut matched: Vec<Run> = step
        .regions
        .iter()
        .filter(|region| region.version == Some(step.from_version))
        .filter_map(|region| {
            Some(Run {
                start: region.start,
                end: region.end,
                match_start: region.match_start?,
            })
        })
        .collect();
    matched.sort_by(|a, b| a.start.total_cmp(&b.start));
    let same_shift = |a: Run, b: Run| {
        let apart = (b.shift() - a.shift()).rem_euclid(step.from_period);
        apart.min(step.from_period - apart) <= EDGE_TOLERANCE_SECONDS
    };
    let mut joined: Vec<Run> = Vec::new();
    for run in matched {
        match joined.last_mut() {
            Some(last) if same_shift(*last, run) => last.end = last.end.max(run.end),
            _ => joined.push(run),
        }
    }
    joined
}

/// The last airing of a stretch of the held cycle that ended by `until`, a whole number of
/// periods later. Gives nothing for a period that is not positive or a stretch not yet aired.
pub fn latest_occurrence(span: Span, period: f64, until: f64) -> Option<Span> {
    let has_period = period.is_finite() && period > 0.0;
    if !has_period || span.end > until {
        return None;
    }
    let cycles = ((until - span.end) / period).floor();
    Some(Span {
        start: span.start + cycles * period,
        end: span.end + cycles * period,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: f64 = 3_000.0;

    fn span(start: f64, end: f64) -> Span {
        Span { start, end }
    }

    fn matched(start: f64, end: f64, version: i64, match_start: f64) -> MatchedRegion {
        MatchedRegion {
            start,
            end,
            version: Some(version),
            match_start: Some(match_start),
        }
    }

    fn new_part(start: f64, end: f64) -> MatchedRegion {
        MatchedRegion {
            start,
            end,
            version: None,
            match_start: None,
        }
    }

    /// Version 2 (held from 10,000 s) after version 1 (held from 1,000 s), with 500 s added
    /// 1,000 s into the cycle.
    fn insertion() -> [MatchedRegion; 3] {
        [
            matched(10_000.0, 11_000.0, 1, 1_000.0),
            new_part(11_000.0, 11_500.0),
            matched(11_500.0, 13_500.0, 1, 2_000.0),
        ]
    }

    fn step(regions: &[MatchedRegion]) -> Step<'_> {
        Step {
            from_version: 1,
            from_period: PERIOD,
            regions,
        }
    }

    #[test]
    fn no_steps_leave_a_stretch_where_it_is() {
        assert_eq!(carry(span(5.0, 9.0), &[]), Some(span(5.0, 9.0)));
    }

    #[test]
    fn a_stretch_moves_with_the_region_that_matched_it() {
        let regions = insertion();

        let carried = carry(span(2_200.0, 2_700.0), &[step(&regions)]);

        assert_eq!(carried, Some(span(11_700.0, 12_200.0)));
    }

    #[test]
    fn a_match_that_wraps_the_cycle_end_still_carries() {
        let regions = [matched(20_000.0, 23_000.0, 1, 3_500.0)];

        let carried = carry(span(1_100.0, 1_200.0), &[step(&regions)]);

        assert_eq!(carried, Some(span(20_600.0, 20_700.0)));
    }

    #[test]
    fn edges_a_little_outside_the_match_are_held_to_it() {
        let regions = insertion();

        let carried = carry(span(1_998.0, 2_500.0), &[step(&regions)]);

        assert_eq!(carried, Some(span(11_500.0, 12_000.0)));
    }

    #[test]
    fn a_stretch_with_something_cut_into_it_is_not_carried() {
        let regions = insertion();

        assert_eq!(carry(span(1_500.0, 2_500.0), &[step(&regions)]), None);
    }

    #[test]
    fn a_stretch_partly_removed_is_not_carried() {
        let regions = [
            matched(10_000.0, 11_000.0, 1, 1_000.0),
            matched(11_000.0, 12_000.0, 1, 2_500.0),
        ];

        assert_eq!(carry(span(1_500.0, 2_800.0), &[step(&regions)]), None);
    }

    #[test]
    fn a_silence_inside_a_stretch_does_not_split_it() {
        let regions = [
            matched(10_000.0, 11_000.0, 1, 1_000.0),
            MatchedRegion {
                start: 11_000.0,
                end: 11_030.0,
                version: None,
                match_start: None,
            },
            matched(11_030.0, 13_000.0, 1, 2_030.0),
        ];

        let carried = carry(span(1_500.0, 2_500.0), &[step(&regions)]);

        assert_eq!(carried, Some(span(10_500.0, 11_500.0)));
    }

    #[test]
    fn a_stretch_no_region_matched_is_not_carried() {
        let regions = [new_part(10_000.0, 13_000.0)];

        assert_eq!(carry(span(1_500.0, 1_800.0), &[step(&regions)]), None);
    }

    #[test]
    fn only_matches_of_the_version_carried_from_count() {
        let regions = [matched(10_000.0, 13_000.0, 7, 1_000.0)];

        assert_eq!(carry(span(1_500.0, 1_800.0), &[step(&regions)]), None);
    }

    #[test]
    fn steps_chain_through_several_changes() {
        let first = insertion();
        let second = [matched(30_000.0, 33_500.0, 2, 10_000.0)];
        let steps = [
            step(&first),
            Step {
                from_version: 2,
                from_period: 3_500.0,
                regions: &second,
            },
        ];

        assert_eq!(
            carry(span(2_200.0, 2_700.0), &steps),
            Some(span(31_700.0, 32_200.0))
        );
    }

    #[test]
    fn the_latest_occurrence_is_the_last_whole_airing() {
        let latest = latest_occurrence(span(100.0, 400.0), PERIOD, 9_300.0);

        assert_eq!(latest, Some(span(6_100.0, 6_400.0)));
    }

    #[test]
    fn an_airing_that_ends_at_the_head_counts() {
        let latest = latest_occurrence(span(100.0, 400.0), PERIOD, 3_400.0);

        assert_eq!(latest, Some(span(3_100.0, 3_400.0)));
    }

    #[test]
    fn nothing_is_given_before_the_stretch_has_aired_or_without_a_period() {
        assert_eq!(latest_occurrence(span(100.0, 400.0), PERIOD, 300.0), None);
        assert_eq!(latest_occurrence(span(100.0, 400.0), 0.0, 9_000.0), None);
        assert_eq!(
            latest_occurrence(span(100.0, 400.0), f64::NAN, 9_000.0),
            None
        );
    }
}
