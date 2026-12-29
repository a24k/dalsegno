//! What a stream has on disk, for its page and `dalsegno status` (NFR-4).

use crate::error::AcquireError;
use crate::retention::audio_cutoff;
use crate::time::at_stream_time;
use dalsegno_core::format::describe_itag;
use dalsegno_store::database::Database;
use dalsegno_store::fragments::HeadSample;
use dalsegno_store::usage::{Amount, TrackUsage};
use serde::Serialize;

const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * MIB;

/// A size in GiB to one decimal, or in whole MiB below a GiB.
pub fn size_text(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes < GIB {
        format!("{:.0} MiB", bytes / MIB)
    } else {
        format!("{:.1} GiB", bytes / GIB)
    }
}

/// A number of fragments and their size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Stored {
    /// Fragments.
    pub fragments: u64,
    /// Their files' size, in bytes.
    pub bytes: u64,
}

impl From<Amount> for Stored {
    fn from(amount: Amount) -> Self {
        Self {
            fragments: amount.fragments,
            bytes: amount.bytes,
        }
    }
}

/// What a stream uses a track for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// The audio the stream is followed by.
    Audio,
    /// The video exports are cut from.
    Video,
    /// Another format, fetched by hand.
    Other,
}

/// Where a stored fragment starts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Moment {
    /// Sequence number.
    pub sq: u64,
    /// Stream time, in seconds.
    pub time: f64,
    /// Wall clock, in epoch milliseconds, once the stream has been followed.
    pub at: Option<i64>,
}

/// One track of a stream. `held`, `recent` and `removable` add up to `total`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrackStorage {
    /// Format.
    pub itag: u32,
    /// What it is for.
    pub kind: TrackKind,
    /// The format in words, where the itag is known.
    pub format: Option<&'static str>,
    /// The first stored fragment.
    pub first: Option<Moment>,
    /// The last stored fragment.
    pub last: Option<Moment>,
    /// Everything stored.
    pub total: Stored,
    /// Kept by a live hold.
    pub held: Stored,
    /// Kept only by the base retention of audio.
    pub recent: Stored,
    /// What the next sweep may remove.
    pub removable: Stored,
}

/// What a stream has on disk.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreamStorage {
    /// All tracks together.
    pub total: Stored,
    /// Audio, then video, then any other format.
    pub tracks: Vec<TrackStorage>,
}

fn moment(
    database: &Database,
    (stream_id, itag, sq): (i64, u32, u64),
    head: Option<&HeadSample>,
) -> Result<Option<Moment>, AcquireError> {
    let row = database
        .fragments_in_range(stream_id, itag, sq, sq)?
        .into_iter()
        .next();
    Ok(row.map(|row| Moment {
        sq,
        time: row.stream_time,
        at: head.map(|head| at_stream_time(head, row.stream_time).round() as i64),
    }))
}

/// Reads what a stream has on disk at `now`. The sizes come from the fragment rows, not from
/// the files.
pub fn storage_of(
    database: &Database,
    stream_id: i64,
    now: i64,
) -> Result<StreamStorage, AcquireError> {
    let stream = database
        .stream(stream_id)?
        .ok_or(AcquireError::NotFound("stream"))?
        .stream;
    let usage = database.stream_usage(stream_id, audio_cutoff(now), now)?;
    let head = database.latest_head_sample(stream_id)?;
    let own = [
        Some((stream.audio_itag, TrackKind::Audio)),
        stream.video_itag.map(|itag| (itag, TrackKind::Video)),
    ];
    let others = usage
        .iter()
        .map(|track| track.itag)
        .filter(|itag| *itag != stream.audio_itag && Some(*itag) != stream.video_itag)
        .map(|itag| (itag, TrackKind::Other));
    let tracks = own
        .into_iter()
        .flatten()
        .chain(others)
        .map(|(itag, kind)| {
            let used = usage.iter().find(|track| track.itag == itag);
            let at = |sq: fn(&TrackUsage) -> u64| match used {
                Some(track) => moment(database, (stream_id, itag, sq(track)), head.as_ref()),
                None => Ok(None),
            };
            let amount = |part: fn(&TrackUsage) -> Amount| used.map(part).unwrap_or_default();
            Ok(TrackStorage {
                itag,
                kind,
                format: describe_itag(itag),
                first: at(|track| track.sq_first)?,
                last: at(|track| track.sq_last)?,
                total: amount(|track| track.held + track.recent + track.removable).into(),
                held: amount(|track| track.held).into(),
                recent: amount(|track| track.recent).into(),
                removable: amount(|track| track.removable).into(),
            })
        })
        .collect::<Result<Vec<_>, AcquireError>>()?;
    let total = usage.iter().fold(Amount::default(), |sum, track| {
        sum + track.held + track.recent + track.removable
    });
    Ok(StreamStorage {
        total: total.into(),
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dalsegno_store::fragments::FragmentRow;
    use dalsegno_store::streams::NewStream;

    const NOW: i64 = 1_793_750_400_000;

    fn with_stream(video_itag: Option<u32>) -> (Database, i64) {
        let database = Database::open_in_memory().unwrap();
        let id = database
            .insert_stream(&NewStream {
                video_id: "abcDEF123_-".to_string(),
                title: "Example TV".to_string(),
                channel_id: None,
                channel_name: None,
                thumbnail_url: None,
                video_itag,
                audio_itag: 140,
                fragment_len: 5.0,
                registered_at: 0,
            })
            .unwrap();
        (database, id)
    }

    fn put(database: &Database, stream_id: i64, itag: u32, sq: u64) {
        database
            .put_fragment(&FragmentRow {
                stream_id,
                itag,
                sq,
                stream_time: sq as f64 * 5.0,
                duration: 5.0,
                size: 100,
                fetched_at: NOW,
            })
            .unwrap();
    }

    #[test]
    fn a_new_stream_shows_its_tracks_with_nothing_stored() {
        let (database, id) = with_stream(Some(248));

        let storage = storage_of(&database, id, NOW).unwrap();

        assert_eq!(storage.total, Stored::default());
        let [audio, video] = storage.tracks.as_slice() else {
            panic!("expected two tracks");
        };
        assert_eq!((audio.itag, audio.kind), (140, TrackKind::Audio));
        assert_eq!((video.itag, video.kind), (248, TrackKind::Video));
        assert_eq!((audio.first, audio.last), (None, None));
    }

    #[test]
    fn the_stored_range_is_dated_from_the_head() {
        let (database, id) = with_stream(None);
        put(&database, id, 140, 10);
        put(&database, id, 140, 12);
        let undated = storage_of(&database, id, NOW).unwrap();
        database
            .put_head_sample(&HeadSample {
                stream_id: id,
                observed_at: NOW,
                head_sq: 20,
                head_time: 100.0,
            })
            .unwrap();

        let dated = storage_of(&database, id, NOW).unwrap();

        assert_eq!(undated.tracks[0].first.unwrap().at, None);
        assert_eq!(
            dated.tracks[0].first,
            Some(Moment {
                sq: 10,
                time: 50.0,
                at: Some(NOW - 50_000),
            })
        );
        assert_eq!(dated.tracks[0].last.unwrap().at, Some(NOW - 40_000));
    }

    #[test]
    fn another_format_is_listed_last_and_counted_in_the_total() {
        let (database, id) = with_stream(Some(248));
        put(&database, id, 140, 1);
        put(&database, id, 1, 1);

        let storage = storage_of(&database, id, NOW).unwrap();

        let last = storage.tracks.last().unwrap();
        assert_eq!(
            (last.itag, last.kind, last.format),
            (1, TrackKind::Other, None)
        );
        assert_eq!(last.removable.bytes, 100);
        assert_eq!(storage.tracks[0].recent.bytes, 100);
        assert_eq!(storage.total.bytes, 200);
    }

    #[test]
    fn a_size_reads_in_gib_or_in_mib_below_one() {
        assert_eq!(size_text(0), "0 MiB");
        assert_eq!(size_text(300 * 1024 * 1024), "300 MiB");
        assert_eq!(size_text(5 * 1024 * 1024 * 1024 / 2), "2.5 GiB");
    }

    #[test]
    fn an_unknown_stream_is_not_found() {
        let (database, _) = with_stream(None);

        assert!(matches!(
            storage_of(&database, 99, NOW),
            Err(AcquireError::NotFound(_))
        ));
    }
}
