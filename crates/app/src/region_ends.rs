//! Where the regions of a clip's change end around a time, as ends for a cut (FR-E2).

use crate::comparison::{Bar, comparison};
use crate::error::AcquireError;
use crate::new_regions::{TO_EXPORT, cycle_period, lineage};
use dalsegno_core::analysis::Span;
use dalsegno_store::clips::ClipStatus;
use dalsegno_store::database::Database;
use dalsegno_store::status::VersionStatus;

/// The airing of `end` nearest to `time` while `version` was on air, whole periods after the held
/// cycle's.
fn nearest_airing(end: f64, version: &VersionStatus, time: f64) -> Option<f64> {
    let period = cycle_period(version);
    if !(period.is_finite() && period > 0.0) {
        return None;
    }
    let airing = end + ((time - end) / period).round().max(0.0) * period;
    let is_on_air =
        airing >= version.on_air_from && version.on_air_until.is_none_or(|until| airing <= until);
    is_on_air.then_some(airing)
}

/// Returns the ends, within `reach` seconds of `time`, of the regions that the clip can have been
/// chosen from: those on both bars of its change, and its new and returning regions in later
/// cycles, through later versions. A clip of no change has none.
pub(crate) fn region_ends(
    database: &Database,
    clip: &ClipStatus,
    time: f64,
    reach: f64,
) -> Result<Vec<f64>, AcquireError> {
    let Some(change_id) = clip.change_id else {
        return Ok(Vec::new());
    };
    let (Some(change), Some(compared)) = (
        database.change_status(change_id)?,
        comparison(database, change_id)?,
    ) else {
        return Ok(Vec::new());
    };
    let on_bars = |bar: Option<Bar>| {
        bar.into_iter()
            .flat_map(|bar| bar.regions)
            .map(|region| region.end)
    };
    let mut ends: Vec<f64> = on_bars(compared.old).chain(on_bars(compared.new)).collect();
    let lineage = lineage(database, &change)?;
    for region in database.change_regions(change_id)? {
        if !TO_EXPORT.contains(&region.class.as_str()) {
            continue;
        }
        let span = Span {
            start: region.start,
            end: region.end,
        };
        ends.extend(
            lineage
                .versions
                .iter()
                .enumerate()
                .filter(|(_, version)| version.stream_id == clip.stream_id)
                .filter_map(|(steps, version)| {
                    let carried = lineage.carry(span, steps)?;
                    nearest_airing(carried.span.end, version, time)
                }),
        );
    }
    ends.retain(|end| (end - time).abs() <= reach);
    Ok(ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::{ClipRequest, create_clip};
    use crate::new_regions::tests::{Fixture, insertion};
    use dalsegno_store::clips::ClipKind;

    /// The ends around `time` for a clip of the fixture's first change, whose new region first
    /// airs at 2,200–2,700 s.
    fn ends_around(time: f64) -> Vec<f64> {
        let fixture = Fixture::new(insertion);
        let request = ClipRequest {
            change_id: fixture.changes[0],
            kind: ClipKind::Addition,
            version_id: None,
            start: time - 100.0,
            end: time,
        };
        let clip = create_clip(&fixture.database, &request).unwrap();
        let mut ends = region_ends(&fixture.database, &clip, time, 20.0).unwrap();
        ends.dedup();
        ends
    }

    #[test]
    fn the_first_airing_of_a_region_gives_its_end() {
        assert_eq!(ends_around(2_710.0), [2_700.0]);
    }

    #[test]
    fn a_later_cycle_gives_the_end_whole_periods_on() {
        assert_eq!(ends_around(5_695.0), [5_700.0]);
    }

    // 500 s were added before the region, and the later version's period is 3,500 s.
    #[test]
    fn a_later_version_gives_the_end_where_the_region_moved_to() {
        assert_eq!(ends_around(19_190.0), [19_200.0]);
    }

    #[test]
    fn an_end_out_of_reach_is_left_out() {
        assert!(ends_around(2_800.0).is_empty());
    }

    #[test]
    fn a_clip_of_no_change_has_no_region() {
        let fixture = Fixture::new(insertion);
        let request = ClipRequest {
            change_id: fixture.changes[0],
            kind: ClipKind::Addition,
            version_id: None,
            start: 2_200.0,
            end: 2_700.0,
        };
        let clip = ClipStatus {
            change_id: None,
            ..create_clip(&fixture.database, &request).unwrap()
        };

        let ends = region_ends(&fixture.database, &clip, 2_700.0, 20.0).unwrap();

        assert!(ends.is_empty());
    }
}
