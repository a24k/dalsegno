//! What each sweep removed and what it left on disk, kept to show the use of disk over time
//! (NFR-4).

use crate::database::{Database, StoreError};
use crate::usage::Amount;
use rusqlite::{Row, params};

/// A sweep that finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepRecord {
    /// When it ran.
    pub at: i64,
    /// What it removed.
    pub removed: Amount,
    /// What was free on the data volume after it, in bytes, unless it could not be read.
    pub free: Option<u64>,
}

/// What a sweep left of one track. `held` and `unheld` add up to all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackSample {
    /// Format.
    pub itag: u32,
    /// Kept by a live hold.
    pub held: Amount,
    /// The part of `held` that only holds of versions keep.
    pub version_only: Amount,
    /// Under no live hold, so a later sweep may remove it.
    pub unheld: Amount,
}

/// A sweep, and what it left of one stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSample {
    /// The sweep.
    pub sweep: SweepRecord,
    /// The stream's tracks that had fragments, in `itag` order.
    pub tracks: Vec<TrackSample>,
}

fn amount(row: &Row<'_>, column: usize) -> rusqlite::Result<Amount> {
    Ok(Amount {
        fragments: row.get::<_, i64>(column)? as u64,
        bytes: row.get::<_, i64>(column + 1)? as u64,
    })
}

/// Reads `at`, both removed amounts and `free_bytes`, starting at `column`.
fn sweep_at(row: &Row<'_>, column: usize) -> rusqlite::Result<SweepRecord> {
    Ok(SweepRecord {
        at: row.get(column)?,
        removed: amount(row, column + 1)?,
        free: row
            .get::<_, Option<i64>>(column + 3)?
            .map(|free| free as u64),
    })
}

impl Database {
    /// Stores a sweep with what it left of each stream, by stream ID.
    pub fn record_sweep(
        &mut self,
        sweep: &SweepRecord,
        samples: &[(i64, TrackSample)],
    ) -> Result<(), StoreError> {
        self.transaction(|transaction| {
            transaction.execute(
                "INSERT INTO sweeps (at, removed_fragments, removed_bytes, free_bytes) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    sweep.at,
                    sweep.removed.fragments as i64,
                    sweep.removed.bytes as i64,
                    sweep.free.map(|free| free as i64),
                ],
            )?;
            let sweep_id = transaction.last_insert_rowid();
            for (stream_id, track) in samples {
                transaction.execute(
                    "INSERT INTO storage_samples (stream_id, sweep_id, itag, \
                     held_fragments, held_bytes, version_fragments, version_bytes, \
                     unheld_fragments, unheld_bytes) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        stream_id,
                        sweep_id,
                        track.itag,
                        track.held.fragments as i64,
                        track.held.bytes as i64,
                        track.version_only.fragments as i64,
                        track.version_only.bytes as i64,
                        track.unheld.fragments as i64,
                        track.unheld.bytes as i64,
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Returns the latest sweep that finished.
    pub fn latest_sweep(&self) -> Result<Option<SweepRecord>, StoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT at, removed_fragments, removed_bytes, free_bytes FROM sweeps \
             ORDER BY id DESC LIMIT 1",
        )?;
        let mut rows = statement.query_map([], |row| sweep_at(row, 0))?;
        Ok(rows.next().transpose()?)
    }

    /// Counts the sweeps that a stream has seen since it was registered.
    pub fn count_stream_samples(&self, stream_id: i64) -> Result<u64, StoreError> {
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM sweeps \
             WHERE at >= (SELECT registered_at FROM streams WHERE id = ?1)",
            [stream_id],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    /// Returns what the sweeps since a stream was registered left of it, newest first. One that
    /// found nothing of the stream has no tracks.
    pub fn stream_samples(
        &self,
        stream_id: i64,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<StreamSample>, StoreError> {
        let mut sweeps = self.connection.prepare_cached(
            "SELECT id, at, removed_fragments, removed_bytes, free_bytes FROM sweeps \
             WHERE at >= (SELECT registered_at FROM streams WHERE id = ?1) \
             ORDER BY id DESC LIMIT ?2 OFFSET ?3",
        )?;
        let page = sweeps
            .query_map(params![stream_id, limit, offset], |row| {
                Ok((row.get::<_, i64>(0)?, sweep_at(row, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        page.into_iter()
            .map(|(sweep_id, sweep)| {
                let tracks = self.track_samples(stream_id, sweep_id)?;
                Ok(StreamSample { sweep, tracks })
            })
            .collect()
    }

    fn track_samples(&self, stream_id: i64, sweep_id: i64) -> Result<Vec<TrackSample>, StoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT itag, held_fragments, held_bytes, version_fragments, version_bytes, \
             unheld_fragments, unheld_bytes FROM storage_samples \
             WHERE stream_id = ?1 AND sweep_id = ?2 ORDER BY itag",
        )?;
        let tracks = statement
            .query_map([stream_id, sweep_id], |row| {
                Ok(TrackSample {
                    itag: row.get(0)?,
                    held: amount(row, 1)?,
                    version_only: amount(row, 3)?,
                    unheld: amount(row, 5)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(tracks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fragments::tests::stream;
    use crate::streams::tests::new_stream;

    fn sweep(at: i64, free: Option<u64>) -> SweepRecord {
        SweepRecord {
            at,
            removed: bytes(at as u64),
            free,
        }
    }

    fn bytes(bytes: u64) -> Amount {
        Amount {
            fragments: 1,
            bytes,
        }
    }

    fn track(itag: u32) -> TrackSample {
        TrackSample {
            itag,
            held: bytes(30),
            version_only: bytes(20),
            unheld: bytes(5),
        }
    }

    #[test]
    fn samples_come_back_newest_first_in_pages() {
        let mut database = Database::open_in_memory().unwrap();
        let id = stream(&database);
        let registered = database.stream(id).unwrap().unwrap().stream.registered_at;
        let (first, second) = (sweep(registered, Some(900)), sweep(registered + 1, None));
        database
            .record_sweep(&first, &[(id, track(248)), (id, track(140))])
            .unwrap();
        database.record_sweep(&second, &[]).unwrap();

        assert_eq!(database.latest_sweep().unwrap(), Some(second));
        assert_eq!(database.count_stream_samples(id).unwrap(), 2);
        assert_eq!(
            database.stream_samples(id, 10, 0).unwrap(),
            [
                StreamSample {
                    sweep: second,
                    tracks: vec![],
                },
                StreamSample {
                    sweep: first,
                    tracks: vec![track(140), track(248)],
                },
            ]
        );
        let last_page = database.stream_samples(id, 1, 1).unwrap();
        assert_eq!(last_page.len(), 1);
        assert_eq!(last_page[0].sweep, first);
    }

    #[test]
    fn a_stream_leaves_out_other_streams_and_sweeps_before_it() {
        let mut database = Database::open_in_memory().unwrap();
        let id = stream(&database);
        let mut later = new_stream("zzzZZZ999_-");
        later.registered_at = 100;
        let other = database.insert_stream(&later).unwrap();
        database
            .record_sweep(&sweep(99, None), &[(id, track(140))])
            .unwrap();
        database
            .record_sweep(&sweep(100, None), &[(id, track(140))])
            .unwrap();

        let samples = database.stream_samples(other, 10, 0).unwrap();

        assert_eq!(database.count_stream_samples(other).unwrap(), 1);
        assert_eq!(samples.len(), 1);
        assert_eq!((samples[0].sweep.at, samples[0].tracks.len()), (100, 0));
    }

    #[test]
    fn no_sweep_has_run_at_first() {
        let database = Database::open_in_memory().unwrap();

        assert_eq!(database.latest_sweep().unwrap(), None);
    }
}
