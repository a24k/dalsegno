//! What each sweep left on disk, kept so the use of disk can be followed over time (NFR-4).

use crate::acquisition::Library;
use crate::error::AcquireError;
use crate::fetch::lock;
use crate::notify::SWEEP;
use crate::retention::{SweepReport, audio_cutoff, sweep};
use crate::storage::Stored;
use crate::time::now_ms;
use dalsegno_store::database::Database;
use dalsegno_store::samples::{StreamSample, SweepRecord, TrackSample};
use dalsegno_store::usage::Amount;
use serde::Serialize;
use serde_json::json;

/// What a sweep left of one track. `held` and `unheld` add up to all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TrackHistory {
    /// Format.
    pub itag: u32,
    /// Kept by a live hold.
    pub held: Stored,
    /// The part of `held` that only holds of versions keep.
    pub version_only: Stored,
    /// Under no live hold, so a later sweep may remove it.
    pub unheld: Stored,
}

/// What one sweep did, and what it left of a stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StorageSample {
    /// When the sweep ran.
    pub at: i64,
    /// What was free on the data volume after it, in bytes, unless it could not be read.
    pub free: Option<u64>,
    /// What it removed, of every stream.
    pub removed: Stored,
    /// The stream's tracks that had fragments.
    pub tracks: Vec<TrackHistory>,
}

impl From<StreamSample> for StorageSample {
    fn from(sample: StreamSample) -> Self {
        let history = |track: TrackSample| TrackHistory {
            itag: track.itag,
            held: track.held.into(),
            version_only: track.version_only.into(),
            unheld: track.unheld.into(),
        };
        Self {
            at: sample.sweep.at,
            free: sample.sweep.free,
            removed: sample.sweep.removed.into(),
            tracks: sample.tracks.into_iter().map(history).collect(),
        }
    }
}

/// Returns a page of a stream's samples, newest first, and how many there are in all.
pub fn storage_history(
    database: &Database,
    stream_id: i64,
    limit: u32,
    offset: u32,
) -> Result<(u64, Vec<StorageSample>), AcquireError> {
    if database.stream(stream_id)?.is_none() {
        return Err(AcquireError::NotFound("stream"));
    }
    let samples = database.stream_samples(stream_id, limit, offset)?;
    Ok((
        database.count_stream_samples(stream_id)?,
        samples.into_iter().map(StorageSample::from).collect(),
    ))
}

/// Stores what a sweep at `now` removed and what it left of every stream.
fn record(
    database: &mut Database,
    report: &SweepReport,
    free: Option<u64>,
    now: i64,
) -> Result<(), AcquireError> {
    let mut samples = Vec::new();
    for stream in database.list_streams(u32::MAX, 0)? {
        for track in database.stream_usage(stream.id, audio_cutoff(now), now)? {
            let sample = TrackSample {
                itag: track.itag,
                held: track.held,
                version_only: track.version_only,
                unheld: track.recent + track.removable,
            };
            samples.push((stream.id, sample));
        }
    }
    let sweep = SweepRecord {
        at: now,
        removed: Amount {
            fragments: report.expired + report.orphans,
            bytes: report.bytes,
        },
        free,
    };
    database.record_sweep(&sweep, &samples)?;
    Ok(())
}

impl Library {
    /// Removes what retention allows at `now`, and records what that left on disk.
    pub(crate) fn sweep_at(&self, now: i64) -> Result<SweepReport, AcquireError> {
        let mut database = lock(&self.database)?;
        let report = sweep(&mut database, &self.store, now)?;
        let free = self
            .disk
            .free(self.store.root())
            .inspect_err(|error| tracing::warn!(%error, "the free space could not be read"))
            .ok();
        record(&mut database, &report, free, now)?;
        tracing::info!(
            expired = report.expired,
            orphans = report.orphans,
            temporary = report.temporary,
            repaired = report.repaired,
            bytes = report.bytes,
            free,
            "swept"
        );
        Ok(report)
    }

    /// Queues the post that says a sweep failed, so the disk does not fill unnoticed until the
    /// next daily summary.
    pub fn post_failed_sweep(&self, job: i64, error: &str) -> Result<(), AcquireError> {
        let body = json!({ "error": error });
        lock(&self.database)?.enqueue_notification(
            SWEEP,
            &format!("sweep:{job}:failed"),
            &body.to_string(),
            now_ms(),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::DiskSpace;
    use dalsegno_store::fragments::FragmentRow;
    use dalsegno_store::streams::NewStream;
    use std::io;
    use std::time::Duration;

    const NOW: i64 = 1_793_750_400_000;
    const DAY_MS: i64 = 86_400_000;

    fn library(data: &std::path::Path, free: fn() -> io::Result<u64>) -> (Library, i64) {
        let mut library = Library::open(data).unwrap();
        library.disk = DiskSpace::reading(move |_| free(), Duration::from_secs(1));
        let stream = lock(&library.database)
            .unwrap()
            .insert_stream(&NewStream {
                video_id: "abcDEF123_-".to_string(),
                title: "Example TV".to_string(),
                channel_id: None,
                channel_name: None,
                thumbnail_url: None,
                video_itag: Some(248),
                audio_itag: 140,
                fragment_len: 5.0,
                registered_at: 0,
            })
            .unwrap();
        (library, stream)
    }

    fn put(library: &Library, stream_id: i64, sq: u64, bytes: &[u8], fetched_at: i64) {
        library.store.write(stream_id, 140, sq, bytes).unwrap();
        lock(&library.database)
            .unwrap()
            .put_fragment(&FragmentRow {
                stream_id,
                itag: 140,
                sq,
                stream_time: sq as f64 * 5.0,
                duration: 5.0,
                size: bytes.len() as u64,
                fetched_at,
            })
            .unwrap();
    }

    #[test]
    fn a_sweep_records_what_it_removed_and_what_it_left() {
        let data = tempfile::tempdir().unwrap();
        let (library, stream) = library(data.path(), || Ok(5_000));
        put(&library, stream, 1, b"old", NOW - 15 * DAY_MS);
        put(&library, stream, 2, b"young", NOW);

        library.sweep_at(NOW).unwrap();

        let database = lock(&library.database).unwrap();
        let (total, samples) = storage_history(&database, stream, 10, 0).unwrap();
        let one = |bytes| Stored {
            fragments: 1,
            bytes,
        };
        assert_eq!(total, 1);
        assert_eq!(
            samples,
            [StorageSample {
                at: NOW,
                free: Some(5_000),
                removed: one(3),
                tracks: vec![TrackHistory {
                    itag: 140,
                    held: Stored::default(),
                    version_only: Stored::default(),
                    unheld: one(5),
                }],
            }]
        );
    }

    #[test]
    fn free_space_that_cannot_be_read_does_not_stop_the_sweep() {
        let data = tempfile::tempdir().unwrap();
        let (library, stream) = library(data.path(), || Err(io::Error::other("no volume")));

        library.sweep_at(NOW).unwrap();

        let database = lock(&library.database).unwrap();
        let (_, samples) = storage_history(&database, stream, 10, 0).unwrap();
        assert_eq!((samples[0].free, samples[0].tracks.len()), (None, 0));
    }

    #[test]
    fn an_unknown_stream_has_no_history() {
        let database = Database::open_in_memory().unwrap();

        assert!(matches!(
            storage_history(&database, 99, 10, 0),
            Err(AcquireError::NotFound(_))
        ));
    }

    #[test]
    fn a_failed_sweep_is_queued_once_per_job() {
        let data = tempfile::tempdir().unwrap();
        let (library, _) = library(data.path(), || Ok(0));

        library
            .post_failed_sweep(3, "read-only file system")
            .unwrap();
        library
            .post_failed_sweep(3, "read-only file system")
            .unwrap();

        let database = lock(&library.database).unwrap();
        let queued = database.pending_notifications(10).unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].subject, "sweep:3:failed");
    }
}
