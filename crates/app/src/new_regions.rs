//! The new regions of a change as they stand now: whether their first airing is stored or still
//! in the DVR, and where they lie in the latest cycle of the version on air (FR-E1, FR-U4).

use crate::error::AcquireError;
use crate::monitor::DVR_MS;
use dalsegno_core::analysis::{Carried, MatchedRegion, Span, Step, carry, latest_occurrence};
use dalsegno_store::database::Database;
use dalsegno_store::status::{ChangeStatus, RegionStatus, VersionStatus};
use serde::Serialize;

const MILLIS_PER_SECOND: f64 = 1_000.0;
/// Classes whose video may never have been exported (FR-E1).
pub(crate) const TO_EXPORT: [&str; 2] = ["new", "revival"];
/// Regions that say nothing either way (D-05).
const NO_DATA: &str = "no_data";
/// Regions in the earlier version's time, which have no place in the later cycle.
pub(crate) const DELETED: &str = "deleted";

/// How much of a region's first airing is stored as video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoStored {
    /// Every fragment.
    Stored,
    /// Some of them.
    Partial,
    /// None.
    Missing,
}

/// Why a new region has no place in the latest cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unplaced {
    /// The change made no new version.
    NoNewVersion,
    /// A later change removed its start or its end.
    Reshaped,
    /// The version on air is on another stream.
    OtherStream,
    /// The stream has not been followed, so nothing says where it is now.
    NotFollowed,
}

/// Where a new region lies in the latest cycle, or why it does not.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Latest {
    /// Its last whole airing, in stream time.
    Placed {
        /// Start.
        start: f64,
        /// End.
        end: f64,
        /// The version it is in.
        version: i64,
        /// Whether a later change put something inside it or took something out.
        changed_inside: bool,
    },
    /// It has none.
    Unplaced {
        /// Why.
        reason: Unplaced,
    },
}

/// One new or returning region of a change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NewRegionPlace {
    /// Row ID of the region.
    pub region_id: i64,
    /// How much of its first airing is stored as video.
    pub video: VideoStored,
    /// Whether its first airing is still in the DVR, when the stream has been followed.
    pub first_airing_in_dvr: Option<bool>,
    /// Where it lies in the latest cycle.
    pub latest: Latest,
}

/// Returns the new and returning regions of a change as they stand at `now_ms`.
pub fn new_region_places(
    database: &Database,
    change_id: i64,
    now_ms: i64,
) -> Result<Vec<NewRegionPlace>, AcquireError> {
    let change = database
        .change_status(change_id)?
        .ok_or(AcquireError::NotFound("change"))?;
    let regions: Vec<RegionStatus> = database
        .change_regions(change_id)?
        .into_iter()
        .filter(|region| TO_EXPORT.contains(&region.class.as_str()))
        .collect();
    if regions.is_empty() {
        return Ok(Vec::new());
    }
    let lineage = lineage(database, &change)?;
    regions
        .iter()
        .map(|region| place(database, &change, &lineage, region, now_ms))
        .collect()
}

/// One later comparison, owning its regions.
struct OwnedStep {
    from_version: i64,
    from_period: f64,
    to_period: f64,
    regions: Vec<MatchedRegion>,
}

/// The comparisons after a change.
pub(crate) struct Lineage {
    steps: Vec<OwnedStep>,
    /// The version the change made and those each step leads to, so one more than the steps.
    /// Empty when the change made none.
    pub(crate) versions: Vec<VersionStatus>,
}

impl Lineage {
    /// Carries a stretch of the version the change made into the one `steps` later.
    pub(crate) fn carry(&self, span: Span, steps: usize) -> Option<Carried> {
        let steps: Vec<Step<'_>> = self
            .steps
            .iter()
            .take(steps)
            .map(|step| Step {
                from_version: step.from_version,
                from_period: step.from_period,
                to_period: step.to_period,
                regions: &step.regions,
            })
            .collect();
        carry(span, &steps)
    }
}

/// The period to step whole cycles with. Stepping many of them magnifies any error, so the
/// measured video period is used once there is one.
pub(crate) fn cycle_period(version: &VersionStatus) -> f64 {
    version.period_video.unwrap_or(version.period_audio)
}

pub(crate) fn lineage(database: &Database, change: &ChangeStatus) -> Result<Lineage, AcquireError> {
    let Some(mut version) = change.new_version_id else {
        return Ok(Lineage {
            steps: Vec::new(),
            versions: Vec::new(),
        });
    };
    let mut steps = Vec::new();
    let mut versions = vec![version_status(database, version)?];
    while let Some(next) = database.change_after_version(version)? {
        // Versions only go forward, which also ends the walk on a bad row.
        let Some(new_version) = next.new_version_id.filter(|id| *id > version) else {
            break;
        };
        let regions = database
            .change_regions(next.id)?
            .iter()
            .filter(|region| region.class != DELETED)
            .map(|region| MatchedRegion {
                start: region.start,
                end: region.end,
                version: region.match_version,
                match_start: region.match_start,
                is_silent: region.class == NO_DATA,
            })
            .collect();
        let next_version = version_status(database, new_version)?;
        steps.push(OwnedStep {
            from_version: version,
            // `match_start` was folded into the held cycle with the audio period, so it unfolds
            // with the same one.
            from_period: version_status(database, version)?.period_audio,
            to_period: next_version.period_audio,
            regions,
        });
        versions.push(next_version);
        version = new_version;
    }
    Ok(Lineage { steps, versions })
}

pub(crate) fn version_status(database: &Database, id: i64) -> Result<VersionStatus, AcquireError> {
    Ok(database
        .version_status(id)?
        .ok_or(AcquireError::NotFound("version"))?
        .0)
}

fn place(
    database: &Database,
    change: &ChangeStatus,
    lineage: &Lineage,
    region: &RegionStatus,
    now_ms: i64,
) -> Result<NewRegionPlace, AcquireError> {
    let head = database.latest_head_sample(change.stream_id)?;
    let first_airing_in_dvr = head.map(|head| {
        let aired_ms =
            head.observed_at as f64 - (head.head_time - region.start) * MILLIS_PER_SECOND;
        (now_ms as f64 - aired_ms) < DVR_MS as f64
    });
    let span = Span {
        start: region.start,
        end: region.end,
    };
    let latest = match (lineage.versions.last(), head) {
        (None, _) => unplaced(Unplaced::NoNewVersion),
        (Some(last), _) if last.stream_id != change.stream_id => unplaced(Unplaced::OtherStream),
        (Some(_), None) => unplaced(Unplaced::NotFollowed),
        (Some(last), Some(head)) => lineage
            .carry(span, lineage.steps.len())
            .and_then(|carried| {
                latest_occurrence(carried.span, cycle_period(last), head.head_time)
                    .map(|found| (found, carried.changed_inside))
            })
            .map_or(unplaced(Unplaced::Reshaped), |(found, changed_inside)| {
                Latest::Placed {
                    start: found.start,
                    end: found.end,
                    version: last.id,
                    changed_inside,
                }
            }),
    };
    Ok(NewRegionPlace {
        region_id: region.id,
        video: video_stored(database, change.stream_id, span)?,
        first_airing_in_dvr,
        latest,
    })
}

fn unplaced(reason: Unplaced) -> Latest {
    Latest::Unplaced { reason }
}

fn video_stored(
    database: &Database,
    stream_id: i64,
    span: Span,
) -> Result<VideoStored, AcquireError> {
    let stream = database
        .stream(stream_id)?
        .ok_or(AcquireError::NotFound("stream"))?;
    let audio = stream.stream.audio_itag;
    let first = database.fragment_at_time(stream_id, audio, span.start)?;
    let last = database.fragment_at_time(stream_id, audio, span.end)?;
    let (Some(video), Some(first), Some(last)) = (stream.stream.video_itag, first, last) else {
        return Ok(VideoStored::Missing);
    };
    let stored = database
        .fragments_in_range(stream_id, video, first, last)?
        .len() as u64;
    Ok(match stored {
        0 => VideoStored::Missing,
        count if count > last.saturating_sub(first) => VideoStored::Stored,
        _ => VideoStored::Partial,
    })
}

#[cfg(test)]
pub(crate) mod tests;
