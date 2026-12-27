//! What of a change has been exported, worked out from its clips.
//!
//! An added part loops, so a clip may hold any airing of it: the first, one in a later cycle, or
//! one in a version that came after.

use crate::error::AcquireError;
use crate::new_regions::{DELETED, Lineage, TO_EXPORT, cycle_period, lineage, version_status};
use dalsegno_core::analysis::Span;
use dalsegno_store::clips::{ClipState, ClipStatus};
use dalsegno_store::database::Database;
use dalsegno_store::status::{ChangeStatus, RegionStatus, VersionStatus};

/// A region is exported once clips hold this share of it, as cuts and region edges differ by a
/// few seconds.
const EXPORTED_SHARE: f64 = 0.9;
const CONFIRMED: &str = "confirmed";
/// Classes of region that a clip can keep something of.
pub const CAN_EXPORT: [&str; 3] = ["new", "revival", DELETED];

/// What of a change has been exported.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exported {
    /// Row IDs of the regions that clips hold: new, returning and deleted ones.
    pub regions: Vec<i64>,
    /// Whether nothing is left to ask of the operator: every new and returning region is
    /// exported, or every deleted one when the change added none.
    pub is_done: bool,
    /// Whether the DVR deadline binds nothing: no part that the old version lost is still to be
    /// exported (D-23). False while there is no comparison to say.
    pub is_deadline_free: bool,
}

/// Works out what of a change has been exported.
pub fn exported(database: &Database, change: &ChangeStatus) -> Result<Exported, AcquireError> {
    if change.state != CONFIRMED {
        return Ok(Exported::default());
    }
    let regions = database.change_regions(change.id)?;
    let clips: Vec<Span> = database
        .change_clips(change.id)?
        .iter()
        .filter(|clip| clip.state == ClipState::Exported && clip.stream_id == change.stream_id)
        .filter_map(span_of)
        .collect();
    let held = if clips.is_empty() {
        Vec::new()
    } else {
        held_regions(database, change, &regions, &clips)?
    };
    let of = |classes: &[&str]| -> Vec<i64> {
        regions
            .iter()
            .filter(|region| classes.contains(&region.class.as_str()))
            .map(|region| region.id)
            .collect()
    };
    let (added, deleted) = (of(&TO_EXPORT), of(&[DELETED]));
    let all_held = |ids: &[i64]| ids.iter().all(|id| held.contains(id));
    let asked = if added.is_empty() { &deleted } else { &added };
    Ok(Exported {
        is_done: !asked.is_empty() && all_held(asked),
        is_deadline_free: !regions.is_empty() && all_held(&deleted),
        regions: held,
    })
}

fn span_of(clip: &ClipStatus) -> Option<Span> {
    Some(Span {
        start: clip.start?,
        end: clip.end?,
    })
}

fn held_regions(
    database: &Database,
    change: &ChangeStatus,
    regions: &[RegionStatus],
    clips: &[Span],
) -> Result<Vec<i64>, AcquireError> {
    let lineage = lineage(database, change)?;
    let old = change
        .old_version_id
        .map(|id| version_status(database, id))
        .transpose()?;
    let is_held = |region: &&RegionStatus| {
        let span = Span {
            start: region.start,
            end: region.end,
        };
        let pieces: Vec<(f64, f64)> = match region.class.as_str() {
            DELETED => old
                .iter()
                .flat_map(|old| of_old(span, old, clips))
                .collect(),
            class if TO_EXPORT.contains(&class) => of_new(span, &lineage, clips),
            _ => return false,
        };
        covered(pieces) >= EXPORTED_SHARE
    };
    Ok(regions
        .iter()
        .filter(is_held)
        .map(|region| region.id)
        .collect())
}

fn middle(span: Span) -> f64 {
    (span.start + span.end) / 2.0
}

/// The shares of a deleted region that clips of the old version hold.
fn of_old(span: Span, old: &VersionStatus, clips: &[Span]) -> Vec<(f64, f64)> {
    clips
        .iter()
        .filter(|clip| {
            let at = middle(**clip);
            old.on_air_from <= at && old.on_air_until.is_none_or(|until| at < until)
        })
        .flat_map(|clip| shares(span, cycle_period(old), *clip))
        .collect()
}

/// The shares of an added region that clips hold, each read in the version on air at its time.
fn of_new(span: Span, lineage: &Lineage, clips: &[Span]) -> Vec<(f64, f64)> {
    clips
        .iter()
        .filter_map(|clip| {
            let steps = lineage
                .versions
                .iter()
                .rposition(|version| version.on_air_from <= middle(*clip))?;
            let period = cycle_period(lineage.versions.get(steps)?);
            Some(shares(lineage.carry(span, steps)?.span, period, *clip))
        })
        .flatten()
        .collect()
}

/// The parts of a looping stretch that a clip holds, each as a start and an end from 0 to 1.
fn shares(span: Span, period: f64, clip: Span) -> Vec<(f64, f64)> {
    let length = span.end - span.start;
    if !(period.is_finite() && period > 0.0 && length > 0.0) {
        return Vec::new();
    }
    let first = ((clip.start - span.end) / period).ceil() as i64;
    let last = ((clip.end - span.start) / period).floor() as i64;
    (first..=last)
        .map(|cycle| {
            let start = span.start + cycle as f64 * period;
            let share = |time: f64| ((time - start) / length).clamp(0.0, 1.0);
            (share(clip.start), share(clip.end))
        })
        .collect()
}

/// How much of 0 to 1 the pieces cover together.
fn covered(mut pieces: Vec<(f64, f64)>) -> f64 {
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (total, _) =
        pieces
            .into_iter()
            .fold((0.0, 0.0), |(total, reached): (f64, f64), (start, end)| {
                (
                    total + (end - start.max(reached)).max(0.0),
                    reached.max(end),
                )
            });
    total
}

#[cfg(test)]
mod tests;
