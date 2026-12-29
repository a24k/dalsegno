//! How much disk a stream's fragments take, by why they are still there (NFR-4).

use crate::database::{Database, StoreError};
use rusqlite::params;
use std::ops::{Add, Sub};

/// A number of fragments and their size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Amount {
    /// Fragments.
    pub fragments: u64,
    /// Their files' size, in bytes.
    pub bytes: u64,
}

impl Add for Amount {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            fragments: self.fragments + other.fragments,
            bytes: self.bytes + other.bytes,
        }
    }
}

/// What one track of a stream stores. Each fragment counts in one of the three amounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackUsage {
    /// Format.
    pub itag: u32,
    /// Lowest stored `sq`.
    pub sq_first: u64,
    /// Highest stored `sq`.
    pub sq_last: u64,
    /// Kept by a live hold, whatever its age.
    pub held: Amount,
    /// The part of `held` that only holds of versions keep.
    pub version_only: Amount,
    /// Kept only by the base retention of audio.
    pub recent: Amount,
    /// Kept by nothing, so the next sweep may remove it.
    pub removable: Amount,
}

impl Sub for Amount {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            fragments: self.fragments.saturating_sub(other.fragments),
            bytes: self.bytes.saturating_sub(other.bytes),
        }
    }
}

/// The fragments of a range, by whether base retention still covers them.
#[derive(Debug, Clone, Copy, Default)]
struct RangeUsage {
    recent: Amount,
    past: Amount,
}

/// Which holds to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoldKinds {
    All,
    /// Those of changes and clips.
    NotVersions,
}

/// Joins ranges that overlap or touch, given in order of their start.
fn merged(ranges: impl IntoIterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
    ranges.into_iter().fold(Vec::new(), |mut joined, range| {
        match joined.last_mut() {
            Some(last) if range.0 <= last.1.saturating_add(1) => last.1 = last.1.max(range.1),
            _ => joined.push(range),
        }
        joined
    })
}

impl Database {
    /// Adds up a stream's fragments by format, in `itag` order, as the sweep would judge them.
    ///
    /// Holds are joined into ranges first, as looking each fragment up in the holds, as the sweep
    /// does, takes many times longer over weeks of audio.
    pub fn stream_usage(
        &self,
        stream_id: i64,
        audio_cutoff: i64,
        now: i64,
    ) -> Result<Vec<TrackUsage>, StoreError> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT DISTINCT itag FROM fragments WHERE stream_id = ?1")?;
        let itags = statement
            .query_map([stream_id], |row| row.get(0))?
            .collect::<Result<Vec<u32>, _>>()?;
        let mut tracks = Vec::new();
        for itag in itags {
            let Some((sq_first, sq_last)) = self.fragment_bounds(stream_id, itag)? else {
                continue;
            };
            let track = (stream_id, itag);
            let all = self.range_usage(track, (0, i64::MAX), audio_cutoff)?;
            let mut held = RangeUsage::default();
            for range in merged(self.live_hold_ranges(track, HoldKinds::All, now)?) {
                let part = self.range_usage(track, range, audio_cutoff)?;
                held.recent = held.recent + part.recent;
                held.past = held.past + part.past;
            }
            let mut held_otherwise = Amount::default();
            for range in merged(self.live_hold_ranges(track, HoldKinds::NotVersions, now)?) {
                let part = self.range_usage(track, range, audio_cutoff)?;
                held_otherwise = held_otherwise + part.recent + part.past;
            }
            tracks.push(TrackUsage {
                itag,
                sq_first,
                sq_last,
                held: held.recent + held.past,
                version_only: held.recent + held.past - held_otherwise,
                recent: all.recent - held.recent,
                removable: all.past - held.past,
            });
        }
        tracks.sort_unstable_by_key(|track| track.itag);
        Ok(tracks)
    }

    /// Returns the ranges of a track's live holds, in order of their start.
    fn live_hold_ranges(
        &self,
        (stream_id, itag): (i64, u32),
        kinds: HoldKinds,
        now: i64,
    ) -> Result<Vec<(i64, i64)>, StoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT sq_first, sq_last FROM retention_holds \
             WHERE stream_id = ?1 AND itag = ?2 AND (expires_at IS NULL OR expires_at > ?3) \
             AND (?4 OR version_id IS NULL) \
             ORDER BY sq_first",
        )?;
        let ranges = statement
            .query_map(
                params![stream_id, itag, now, kinds == HoldKinds::All],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?
            .collect::<Result<_, _>>()?;
        Ok(ranges)
    }

    fn range_usage(
        &self,
        (stream_id, itag): (i64, u32),
        (first, last): (i64, i64),
        audio_cutoff: i64,
    ) -> Result<RangeUsage, StoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT COUNT(*), COALESCE(SUM(f.size), 0), \
             COUNT(*) FILTER (WHERE f.itag = s.audio_itag AND f.fetched_at >= ?5), \
             COALESCE(SUM(f.size) FILTER (WHERE f.itag = s.audio_itag AND f.fetched_at >= ?5), 0) \
             FROM fragments f JOIN streams s ON s.id = f.stream_id \
             WHERE f.stream_id = ?1 AND f.itag = ?2 AND f.sq BETWEEN ?3 AND ?4",
        )?;
        let (all, recent) =
            statement.query_row(params![stream_id, itag, first, last, audio_cutoff], |row| {
                let amount = |column: usize| -> rusqlite::Result<Amount> {
                    Ok(Amount {
                        fragments: row.get::<_, i64>(column)? as u64,
                        bytes: row.get::<_, i64>(column + 1)? as u64,
                    })
                };
                Ok((amount(0)?, amount(2)?))
            })?;
        Ok(RangeUsage {
            recent,
            past: all - recent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fragments::FragmentRow;
    use crate::fragments::tests::{fragment, stream};
    use crate::retention::{HoldOwner, NewHold};
    use crate::streams::tests::new_stream;

    const NOW: i64 = 10_000;
    const CUTOFF: i64 = 5_000;

    fn amount(fragments: u64) -> Amount {
        Amount {
            fragments,
            bytes: fragments * 100,
        }
    }

    fn put(database: &Database, stream_id: i64, itag: u32, sq: u64, fetched_at: i64) {
        database
            .put_fragment(&FragmentRow {
                fetched_at,
                ..fragment(stream_id, itag, sq)
            })
            .unwrap();
    }

    fn hold(database: &Database, stream_id: i64, itag: u32, first: u64, last: u64) -> i64 {
        database
            .connection()
            .execute_batch(
                "INSERT OR IGNORE INTO programs (id, short_name, name_template, addition_suffix, \
                 output_dir) VALUES (1, 'Example TV', 't', 's', '/o');
                 INSERT OR IGNORE INTO changes (id, program_id, stream_id, detected_at, state) \
                 VALUES (1, 1, 1, 0, 'dismissed');",
            )
            .unwrap();
        database
            .insert_hold(&NewHold {
                stream_id,
                itag,
                sq_first: first,
                sq_last: last,
                owner: HoldOwner::Change(1),
            })
            .unwrap()
    }

    #[test]
    fn each_fragment_counts_once_by_what_keeps_it() {
        let database = Database::open_in_memory().unwrap();
        let id = stream(&database);
        for sq in 1..=4 {
            put(&database, id, 140, sq, CUTOFF - 1);
        }
        put(&database, id, 140, 5, CUTOFF);
        for sq in 2..=4 {
            put(&database, id, 248, sq, NOW);
        }
        // Two holds that overlap do not count a fragment twice.
        hold(&database, id, 140, 1, 2);
        hold(&database, id, 140, 2, 3);
        hold(&database, id, 248, 4, 9);

        let usage = database.stream_usage(id, CUTOFF, NOW).unwrap();

        assert_eq!(
            usage,
            [
                TrackUsage {
                    itag: 140,
                    sq_first: 1,
                    sq_last: 5,
                    held: amount(3),
                    version_only: amount(0),
                    recent: amount(1),
                    removable: amount(1),
                },
                TrackUsage {
                    itag: 248,
                    sq_first: 2,
                    sq_last: 4,
                    held: amount(1),
                    version_only: amount(0),
                    recent: amount(0),
                    removable: amount(2),
                },
            ]
        );
        let sweepable = database
            .sweep_candidates(CUTOFF, NOW, None, 100)
            .unwrap()
            .len();
        assert_eq!(sweepable, 3);
    }

    #[test]
    fn what_only_versions_hold_leaves_out_what_a_change_holds_too() {
        let database = Database::open_in_memory().unwrap();
        let id = stream(&database);
        for sq in 1..=5 {
            put(&database, id, 248, sq, NOW);
        }
        hold(&database, id, 248, 3, 4);
        database
            .connection()
            .execute_batch(
                "INSERT INTO versions (id, program_id, stream_id, period_audio, anchor_time, \
                 anchor_at, first_seen_at, on_air_from_time) VALUES (1, 1, 1, 9, 0, 0, 0, 0);",
            )
            .unwrap();
        database
            .insert_hold(&NewHold {
                stream_id: id,
                itag: 248,
                sq_first: 1,
                sq_last: 3,
                owner: HoldOwner::Version(1),
            })
            .unwrap();

        let usage = database.stream_usage(id, CUTOFF, NOW).unwrap();

        assert_eq!(
            (usage[0].held, usage[0].version_only, usage[0].removable),
            (amount(4), amount(2), amount(1))
        );
    }

    #[test]
    fn ranges_that_overlap_or_touch_are_joined() {
        assert_eq!(
            merged([(1, 5), (2, 3), (4, 8), (9, 9), (11, 12)]),
            [(1, 9), (11, 12)]
        );
    }

    #[test]
    fn an_expired_hold_keeps_nothing() {
        let database = Database::open_in_memory().unwrap();
        let id = stream(&database);
        put(&database, id, 248, 1, NOW);
        let held = hold(&database, id, 248, 1, 1);

        database.expire_hold(held, NOW).unwrap();

        let usage = database.stream_usage(id, CUTOFF, NOW).unwrap();
        assert_eq!((usage[0].held, usage[0].removable), (amount(0), amount(1)));
    }

    #[test]
    fn a_stream_counts_only_its_own_fragments() {
        let database = Database::open_in_memory().unwrap();
        let id = stream(&database);
        let other = database.insert_stream(&new_stream("zzzZZZ999_-")).unwrap();
        put(&database, other, 140, 1, NOW);

        assert_eq!(database.stream_usage(id, CUTOFF, NOW).unwrap(), []);
    }
}
