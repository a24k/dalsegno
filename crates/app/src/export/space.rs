//! The disk an export needs, and whether it is there (#100). Recording must never wait on an
//! export, so a reserve stays free for it, and the export stops short of that.

use crate::acquisition::Library;
use crate::error::AcquireError;
use dalsegno_io::disk;
use dalsegno_store::database::Database;
use serde::Serialize;
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Kept free for recording, which must never wait on an export.
pub const RECORDING_RESERVE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// How often a running export reads the free space.
pub(crate) const SPACE_CHECK_INTERVAL: Duration = Duration::from_secs(10);
/// The joined intermediate file and the mp4 are each about the size of the fragments they join.
const BUILD_COPIES: u64 = 2;

type FreeBytes = Arc<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

/// Whether the disk has room for an export, as shown before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SpaceCheck {
    /// What the export needs, in bytes, not counting the reserve.
    pub needed: u64,
    /// What is free on the tighter of the directories, in bytes.
    pub free: u64,
    /// What is kept free for recording, in bytes.
    pub reserve: u64,
    /// Whether `free` covers `needed` and the reserve.
    pub enough: bool,
}

/// The fragments of one itag in the range an export covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrackFragments {
    /// Fragments in the range.
    pub(super) range: u64,
    /// Of those, the ones already stored.
    pub(super) stored: u64,
    /// Their size in bytes.
    pub(super) stored_bytes: u64,
}

/// Bytes an export writes, by where they land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SpaceNeed {
    /// The fragments still to fetch, which land in the fragment store.
    pub(super) fetch: u64,
    /// The joined files and the mp4, which land in the work area.
    pub(super) build: u64,
}

/// A directory's filesystem and what is free on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Volume {
    pub(super) device: u64,
    pub(super) free: u64,
}

/// Estimates the space of an export from the average stored fragment of each itag: that size
/// for each fragment still to fetch, and twice it for each fragment of the range in the build.
/// An itag with no stored fragment has no average, so it counts as 0.
pub(super) fn estimate_need(tracks: &[TrackFragments]) -> SpaceNeed {
    tracks
        .iter()
        .fold(SpaceNeed { fetch: 0, build: 0 }, |need, track| {
            let average = track.stored_bytes.checked_div(track.stored).unwrap_or(0);
            let missing = track.range.saturating_sub(track.stored);
            SpaceNeed {
                fetch: need.fetch.saturating_add(average.saturating_mul(missing)),
                build: need.build.saturating_add(
                    average
                        .saturating_mul(track.range)
                        .saturating_mul(BUILD_COPIES),
                ),
            }
        })
}

/// Compares a need and the reserve with the free space. On one device the two parts add up
/// there; on two, each directory holds its own part.
pub(super) fn assess(need: SpaceNeed, store: Volume, work: Volume) -> SpaceCheck {
    let parts = if store.device == work.device {
        vec![(need.fetch.saturating_add(need.build), store.free)]
    } else {
        vec![(need.fetch, store.free), (need.build, work.free)]
    };
    let margin = |(needed, free): &(u64, u64)| i128::from(*free) - i128::from(*needed);
    let (needed, free) = parts
        .iter()
        .copied()
        .min_by_key(margin)
        .unwrap_or((0, store.free));
    SpaceCheck {
        needed,
        free,
        reserve: RECORDING_RESERVE_BYTES,
        enough: parts
            .iter()
            .all(|(needed, free)| *free >= needed.saturating_add(RECORDING_RESERVE_BYTES)),
    }
}

/// How the free space of a directory is read. Tests replace it, so that a lack of space needs
/// no full disk.
#[derive(Clone)]
pub(crate) struct DiskSpace {
    free: FreeBytes,
    /// How often a running export reads it.
    pub(crate) interval: Duration,
}

impl fmt::Debug for DiskSpace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiskSpace")
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

impl Default for DiskSpace {
    fn default() -> Self {
        Self {
            free: Arc::new(disk::free_bytes),
            interval: SPACE_CHECK_INTERVAL,
        }
    }
}

impl DiskSpace {
    /// Reads free space through `free`, every `interval` while an export runs.
    #[cfg(test)]
    pub(crate) fn reading(
        free: impl Fn(&Path) -> io::Result<u64> + Send + Sync + 'static,
        interval: Duration,
    ) -> Self {
        Self {
            free: Arc::new(free),
            interval,
        }
    }

    /// What is free where `directory` is, or would be made.
    pub(crate) fn free(&self, directory: &Path) -> io::Result<u64> {
        (self.free)(existing(directory))
    }

    fn volume(&self, directory: &Path) -> io::Result<Volume> {
        Ok(Volume {
            device: disk::device(existing(directory))?,
            free: self.free(directory)?,
        })
    }
}

/// The nearest part of `path` that exists, as a directory not made yet has no free space of
/// its own.
fn existing(path: &Path) -> &Path {
    path.ancestors()
        .find(|ancestor| ancestor.exists())
        .unwrap_or(path)
}

/// Checks the space for fetching and building `first..=last` of `itags` of a stream.
pub(super) fn space_check(
    library: &Library,
    database: &Database,
    stream_id: i64,
    itags: &[u32],
    (first, last): (u64, u64),
) -> Result<SpaceCheck, AcquireError> {
    let tracks = itags
        .iter()
        .map(|&itag| {
            let (stored, stored_bytes) = database.fragment_totals(stream_id, itag, first, last)?;
            Ok(TrackFragments {
                range: (last + 1).saturating_sub(first),
                stored,
                stored_bytes,
            })
        })
        .collect::<Result<Vec<_>, AcquireError>>()?;
    Ok(assess(
        estimate_need(&tracks),
        library.disk.volume(library.store.root())?,
        library.disk.volume(&library.work)?,
    ))
}

/// Runs until the free space of the fragment store or the work area falls under the reserve,
/// and says so.
pub(super) async fn space_ran_out(library: &Library) -> AcquireError {
    let mut ticker = tokio::time::interval(library.disk.interval);
    loop {
        ticker.tick().await;
        for directory in [library.store.root(), library.work.as_path()] {
            match library.disk.free(directory) {
                Ok(free) if free < RECORDING_RESERVE_BYTES => {
                    return AcquireError::SpaceRanOut { free };
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "free space could not be read"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn track(range: u64, stored: u64, stored_bytes: u64) -> TrackFragments {
        TrackFragments {
            range,
            stored,
            stored_bytes,
        }
    }

    fn volume(device: u64, free: u64) -> Volume {
        Volume { device, free }
    }

    #[test]
    fn the_fetch_is_the_missing_fragments_at_the_average_size() {
        let need = estimate_need(&[track(100, 40, 4_000)]);

        assert_eq!(need.fetch, 6_000);
    }

    #[test]
    fn the_build_is_two_copies_of_the_whole_range() {
        let need = estimate_need(&[track(100, 40, 4_000)]);

        assert_eq!(need.build, 20_000);
    }

    #[test]
    fn each_itag_uses_its_own_average() {
        let need = estimate_need(&[track(10, 10, 1_000), track(10, 5, 5_000)]);

        assert_eq!(need.fetch, 5_000);
        assert_eq!(need.build, 2_000 + 20_000);
    }

    #[test]
    fn an_itag_with_nothing_stored_counts_as_nothing() {
        let need = estimate_need(&[track(10, 0, 0)]);

        assert_eq!(need, SpaceNeed { fetch: 0, build: 0 });
    }

    #[test]
    fn one_device_holds_both_parts() {
        let need = SpaceNeed {
            fetch: 3 * GIB,
            build: 5 * GIB,
        };

        let check = assess(need, volume(1, 20 * GIB), volume(1, 20 * GIB));

        assert_eq!((check.needed, check.free), (8 * GIB, 20 * GIB));
        assert!(check.enough);
        assert!(!assess(need, volume(1, 17 * GIB), volume(1, 17 * GIB)).enough);
    }

    #[test]
    fn two_devices_each_hold_their_own_part() {
        let need = SpaceNeed {
            fetch: 3 * GIB,
            build: 5 * GIB,
        };

        assert!(assess(need, volume(1, 14 * GIB), volume(2, 16 * GIB)).enough);
        let short = assess(need, volume(1, 14 * GIB), volume(2, 12 * GIB));
        assert!(!short.enough);
        assert_eq!((short.needed, short.free), (5 * GIB, 12 * GIB));
    }

    #[test]
    fn free_space_under_the_reserve_is_never_enough() {
        let check = assess(
            SpaceNeed { fetch: 0, build: 0 },
            volume(1, GIB),
            volume(1, GIB),
        );

        assert!(!check.enough);
    }
}
