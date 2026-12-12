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
    /// Whether it is silence or a gap, which says nothing either way.
    pub is_silent: bool,
}

/// One later comparison: the version a stretch is carried from, and the regions of the version
/// that followed it.
#[derive(Debug, Clone, Copy)]
pub struct Step<'a> {
    /// The version the stretch is in.
    pub from_version: i64,
    /// That version's period.
    pub from_period: f64,
    /// The period of the version that followed it, whose held cycle a stretch may wrap.
    pub to_period: f64,
    /// The regions of the next version's held cycle.
    pub regions: &'a [MatchedRegion],
}

/// A stretch carried into a later version.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carried {
    /// Where it lies there.
    pub span: Span,
    /// Whether a later change put something inside it or took something out, so that the
    /// stretch there is not quite the one that first aired.
    pub changed_inside: bool,
}

/// Which edge of a stretch a time is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

/// Carries a stretch of a version's held cycle through later comparisons, in order: each edge
/// goes with the matched region that holds it. Gives nothing when an edge has no such region,
/// as when a later change removed it.
pub fn carry(span: Span, steps: &[Step<'_>]) -> Option<Carried> {
    let first = Carried {
        span,
        changed_inside: false,
    };
    steps.iter().try_fold(first, |carried, step| {
        let start = carry_point(carried.span.start, step, Edge::Start)?;
        let end = carry_point(carried.span.end, step, Edge::End)?;
        // An edge past the end of the later held cycle comes out at its start.
        let end = if end < start {
            end + step.to_period
        } else {
            end
        };
        let span = Span { start, end };
        let is_longer_or_shorter =
            (span.length() - carried.span.length()).abs() > EDGE_TOLERANCE_SECONDS;
        Some(Carried {
            span,
            changed_inside: carried.changed_inside
                || is_longer_or_shorter
                || has_something_inside(span, step),
        })
    })
}

/// Where a time of the earlier version lies in the later one. An edge near a matched region's
/// own edge goes to it, as edges move a little between comparisons; one in a silence goes with
/// the shift of the nearest match.
fn carry_point(time: f64, step: &Step<'_>, edge: Edge) -> Option<f64> {
    step.regions
        .iter()
        .filter(|region| region.version == Some(step.from_version))
        .filter_map(|region| Some((region, region.match_start?)))
        .flat_map(|(region, match_start)| {
            let offset = (time - match_start).rem_euclid(step.from_period);
            // Past the region's end, or the same time read as before its start.
            [offset, offset - step.from_period].map(|offset| placed(region, offset, edge))
        })
        .filter(|candidate| {
            candidate.outside <= EDGE_TOLERANCE_SECONDS || is_in_silence(candidate.at, step)
        })
        .min_by(|a, b| {
            a.rank()
                .cmp(&b.rank())
                .then(a.outside.total_cmp(&b.outside))
        })
        .map(|candidate| candidate.at)
}

/// A time placed by one matched region.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    /// Where it lies, held to the region when it is outside by no more than the tolerance.
    at: f64,
    /// How far outside the region it is.
    outside: f64,
    /// Whether it is near the region's own edge of the same kind.
    near_own_edge: bool,
}

impl Candidate {
    fn rank(self) -> (bool, bool, bool) {
        (
            self.outside > EDGE_TOLERANCE_SECONDS,
            !self.near_own_edge,
            self.outside > 0.0,
        )
    }
}

fn placed(region: &MatchedRegion, offset: f64, edge: Edge) -> Candidate {
    let length = region.end - region.start;
    let outside = (-offset).max(offset - length).max(0.0);
    let near_own_edge = match edge {
        Edge::Start => offset.abs() <= EDGE_TOLERANCE_SECONDS,
        Edge::End => (offset - length).abs() <= EDGE_TOLERANCE_SECONDS,
    };
    let at = region.start + offset;
    Candidate {
        at: if outside <= EDGE_TOLERANCE_SECONDS {
            at.clamp(region.start, region.end)
        } else {
            at
        },
        outside,
        near_own_edge,
    }
}

fn is_in_silence(time: f64, step: &Step<'_>) -> bool {
    step.regions
        .iter()
        .any(|region| region.is_silent && (region.start..=region.end).contains(&time))
}

/// Whether anything but the earlier version and silence lies inside a carried stretch, which
/// may wrap the later held cycle.
fn has_something_inside(span: Span, step: &Step<'_>) -> bool {
    let inner = Span {
        start: span.start + EDGE_TOLERANCE_SECONDS,
        end: span.end - EDGE_TOLERANCE_SECONDS,
    };
    let wrapped = Span {
        start: inner.start - step.to_period,
        end: inner.end - step.to_period,
    };
    step.regions
        .iter()
        .filter(|region| !region.is_silent && region.version != Some(step.from_version))
        .any(|region| {
            [inner, wrapped]
                .iter()
                .any(|stretch| region.start < stretch.end && stretch.start < region.end)
        })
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
    const LATER_PERIOD: f64 = 3_500.0;

    fn span(start: f64, end: f64) -> Span {
        Span { start, end }
    }

    fn matched(start: f64, end: f64, version: i64, match_start: f64) -> MatchedRegion {
        MatchedRegion {
            start,
            end,
            version: Some(version),
            match_start: Some(match_start),
            is_silent: false,
        }
    }

    fn new_part(start: f64, end: f64) -> MatchedRegion {
        MatchedRegion {
            start,
            end,
            version: None,
            match_start: None,
            is_silent: false,
        }
    }

    fn silence(start: f64, end: f64) -> MatchedRegion {
        MatchedRegion {
            is_silent: true,
            ..new_part(start, end)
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
            to_period: LATER_PERIOD,
            regions,
        }
    }

    fn whole(start: f64, end: f64) -> Option<Carried> {
        Some(Carried {
            span: span(start, end),
            changed_inside: false,
        })
    }

    fn changed(start: f64, end: f64) -> Option<Carried> {
        Some(Carried {
            span: span(start, end),
            changed_inside: true,
        })
    }

    #[test]
    fn no_steps_leave_a_stretch_where_it_is() {
        assert_eq!(carry(span(5.0, 9.0), &[]), whole(5.0, 9.0));
    }

    #[test]
    fn a_stretch_moves_with_the_region_that_matched_it() {
        let regions = insertion();

        let carried = carry(span(2_200.0, 2_700.0), &[step(&regions)]);

        assert_eq!(carried, whole(11_700.0, 12_200.0));
    }

    #[test]
    fn a_match_that_wraps_the_cycle_end_still_carries() {
        let regions = [matched(20_000.0, 23_000.0, 1, 3_500.0)];

        let carried = carry(span(1_100.0, 1_200.0), &[step(&regions)]);

        assert_eq!(carried, whole(20_600.0, 20_700.0));
    }

    #[test]
    fn an_edge_near_a_match_edge_goes_to_it() {
        let regions = insertion();

        let carried = carry(span(1_998.0, 2_500.0), &[step(&regions)]);

        assert_eq!(carried, whole(11_500.0, 12_000.0));
    }

    #[test]
    fn a_stretch_with_something_put_inside_is_carried_and_says_so() {
        let regions = insertion();

        let carried = carry(span(1_500.0, 2_500.0), &[step(&regions)]);

        assert_eq!(carried, changed(10_500.0, 12_000.0));
    }

    #[test]
    fn a_short_replacement_inside_that_keeps_the_length_still_says_so() {
        let regions = [
            matched(10_000.0, 11_000.0, 1, 1_000.0),
            new_part(11_000.0, 11_046.0),
            matched(11_046.0, 13_500.0, 1, 2_050.0),
        ];

        let carried = carry(span(1_500.0, 2_500.0), &[step(&regions)]);

        assert_eq!(carried, changed(10_500.0, 11_496.0));
    }

    #[test]
    fn a_stretch_partly_removed_is_carried_and_says_so() {
        let regions = [
            matched(10_000.0, 11_000.0, 1, 1_000.0),
            matched(11_000.0, 12_000.0, 1, 2_500.0),
        ];

        let carried = carry(span(1_500.0, 2_800.0), &[step(&regions)]);

        assert_eq!(carried, changed(10_500.0, 11_300.0));
    }

    #[test]
    fn a_silence_inside_a_stretch_changes_nothing() {
        let regions = [
            matched(10_000.0, 11_000.0, 1, 1_000.0),
            silence(11_000.0, 11_030.0),
            matched(11_030.0, 13_000.0, 1, 2_030.0),
        ];

        let carried = carry(span(1_500.0, 2_500.0), &[step(&regions)]);

        assert_eq!(carried, whole(10_500.0, 11_500.0));
    }

    #[test]
    fn an_edge_in_a_silence_goes_with_the_nearest_match() {
        let regions = [
            silence(10_000.0, 10_060.0),
            matched(10_060.0, 13_000.0, 1, 1_060.0),
        ];

        let carried = carry(span(1_020.0, 1_500.0), &[step(&regions)]);

        assert_eq!(carried, whole(10_020.0, 10_500.0));
    }

    #[test]
    fn a_stretch_across_the_end_of_the_later_held_cycle_is_carried() {
        let regions = [
            matched(10_000.0, 10_100.0, 1, 1_200.0),
            new_part(10_100.0, 13_300.0),
            matched(13_300.0, 13_500.0, 1, 1_000.0),
        ];

        let carried = carry(span(1_100.0, 1_250.0), &[step(&regions)]);

        assert_eq!(carried, whole(13_400.0, 13_550.0));
    }

    #[test]
    fn a_stretch_whose_edge_was_removed_is_not_carried() {
        let regions = [new_part(10_000.0, 13_000.0)];

        assert_eq!(carry(span(1_500.0, 1_800.0), &[step(&regions)]), None);
    }

    #[test]
    fn only_matches_of_the_version_carried_from_count() {
        let regions = [matched(10_000.0, 13_000.0, 7, 1_000.0)];

        assert_eq!(carry(span(1_500.0, 1_800.0), &[step(&regions)]), None);
    }

    #[test]
    fn a_change_inside_is_remembered_through_later_steps() {
        let first = insertion();
        let second = [matched(30_000.0, 33_500.0, 2, 10_000.0)];
        let steps = [
            step(&first),
            Step {
                from_version: 2,
                from_period: LATER_PERIOD,
                to_period: LATER_PERIOD,
                regions: &second,
            },
        ];

        assert_eq!(
            carry(span(1_500.0, 2_500.0), &steps),
            changed(30_500.0, 32_000.0)
        );
    }

    #[test]
    fn steps_chain_through_several_changes() {
        let first = insertion();
        let second = [matched(30_000.0, 33_500.0, 2, 10_000.0)];
        let steps = [
            step(&first),
            Step {
                from_version: 2,
                from_period: LATER_PERIOD,
                to_period: LATER_PERIOD,
                regions: &second,
            },
        ];

        assert_eq!(
            carry(span(2_200.0, 2_700.0), &steps),
            whole(31_700.0, 32_200.0)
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
