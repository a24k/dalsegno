//! Synthetic cycles whose changes are known exactly.
//!
//! A cycle is a playlist of videos with a silence after each, as on a real stream. An edit makes
//! the next version from it and records what is new and what is gone, so no answer is measured.

use crate::audio::{Generator, SILENCE_SECONDS, bins, seconds, silence, video};
use serde::{Deserialize, Serialize};

/// Videos in a cycle. With their lengths this makes a cycle of about two hours.
const VIDEOS: usize = 36;
const VIDEO_SECONDS: (f64, f64) = (90.0, 330.0);
/// One video in this many is flat, which correlates poorly.
const FLAT_EVERY: usize = 6;
const SONG_SECONDS: f64 = 211.0;
/// How much longer a replacement of nearly the same length is.
const NEAR_SECONDS: f64 = 3.0;
/// The slip seen on a real stream, which is no whole number of fragments.
const SLIP_SECONDS: f64 = 4.1;
/// A cycle on a real stream once came this much short.
const LONG_SLIP_SECONDS: f64 = 44.2;

/// New videos of a long addition. Together they outlast the 11 minutes that a comparison keeps
/// clear before a change.
const LONG_ADDITION_VIDEOS: usize = 4;
/// Songs can rise and fall alike for a while and be different audio, in seconds and in the
/// logarithm of the amplitude.
const ALIKE_SECONDS: f64 = 130.0;
const ALIKE_STEP_SECONDS: f64 = 8.0;
const ALIKE_DEPTH: f64 = 1.6;

/// A stretch of a cycle, in seconds from its start.
pub type Stretch = (f64, f64);

/// Where added audio comes from, which decides its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// It never played before.
    New,
    /// It plays elsewhere in the old version.
    OldVersion,
    /// It played in a version before the old one.
    OlderVersion,
}

/// A stretch that only the new version plays, in its own time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Added {
    /// Where it plays.
    pub stretch: Stretch,
    /// Where it comes from.
    pub origin: Origin,
}

/// What happens between the old version and the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Nothing.
    Unchanged,
    /// Nothing, but the audio is 3 dB louder.
    UnchangedLouder,
    /// Nothing, but the audio is noisy.
    UnchangedNoisy,
    /// Playback skips a few seconds inside a video.
    Slip,
    /// The cycle before skipped a few seconds, and this one does not.
    SlipBack,
    /// Playback skips a few seconds inside a flat video, and the audio is noisy.
    SlipInFlat,
    /// Playback skips most of a minute.
    LongSlip,
    /// One video more.
    Insertion,
    /// One video more, and the audio is 3 dB louder.
    InsertionLouder,
    /// One video more, and the audio is noisy.
    InsertionNoisy,
    /// Three videos more in a row.
    InsertionOfThree,
    /// Four videos more in a row, each of which rises and falls like an old one for two minutes.
    LongInsertionAlike,
    /// The same new video in three places.
    RepeatedInsertion,
    /// A second play of a video that the cycle already has.
    CopiedVideo,
    /// A video of a version before the old one returns.
    ReturningVideo,
    /// One more play of a video that the cycle has in three places.
    RecurringVideo,
    /// The same, right before a new video.
    RecurringBeforeNew,
    /// The same, between two new videos.
    RecurringInsideNew,
    /// Two videos make way for one of another length.
    Replacement,
    /// A stretch of 60 s replaced inside a video.
    #[serde(rename = "equal_length_60")]
    EqualLength60,
    /// A stretch of 90 s replaced inside a video.
    #[serde(rename = "equal_length_90")]
    EqualLength90,
    /// A whole video replaced by one of the same length.
    EqualLengthVideo,
    /// A whole video replaced by one a few seconds longer.
    NearLengthVideo,
    /// Two videos fewer.
    Shrinkage,
}

impl Kind {
    /// Every kind, in the order of the report.
    pub const ALL: [Self; 24] = [
        Self::Unchanged,
        Self::UnchangedLouder,
        Self::UnchangedNoisy,
        Self::Slip,
        Self::SlipBack,
        Self::SlipInFlat,
        Self::LongSlip,
        Self::Insertion,
        Self::InsertionLouder,
        Self::InsertionNoisy,
        Self::InsertionOfThree,
        Self::LongInsertionAlike,
        Self::RepeatedInsertion,
        Self::CopiedVideo,
        Self::ReturningVideo,
        Self::RecurringVideo,
        Self::RecurringBeforeNew,
        Self::RecurringInsideNew,
        Self::Replacement,
        Self::EqualLength60,
        Self::EqualLength90,
        Self::EqualLengthVideo,
        Self::NearLengthVideo,
        Self::Shrinkage,
    ];

    /// Whether the playlist changed. A slip of playback is not a change.
    pub fn is_change(self) -> bool {
        !matches!(
            self,
            Self::Unchanged
                | Self::UnchangedLouder
                | Self::UnchangedNoisy
                | Self::Slip
                | Self::SlipBack
                | Self::SlipInFlat
                | Self::LongSlip
        )
    }

    /// Whether the new version is recorded louder.
    pub fn is_louder(self) -> bool {
        matches!(self, Self::UnchangedLouder | Self::InsertionLouder)
    }

    /// Whether the new version is recorded with noise.
    pub fn is_noisy(self) -> bool {
        matches!(
            self,
            Self::UnchangedNoisy | Self::InsertionNoisy | Self::SlipInFlat
        )
    }
}

/// Two versions of a cycle and what separates them.
#[derive(Debug, Clone)]
pub struct Case {
    /// What happens between the versions.
    pub kind: Kind,
    /// One cycle of the old version.
    pub old: Vec<f32>,
    /// One cycle of the new version.
    pub new: Vec<f32>,
    /// One cycle of the version before the old one, when it matters.
    pub older: Option<Vec<f32>>,
    /// What only the new version plays there.
    pub added: Vec<Added>,
    /// What only the old version plays, in its own time.
    pub removed: Vec<Stretch>,
    /// Where the playlist changed, in the new version's time. Empty when it did not.
    pub changed_at: Vec<Stretch>,
}

/// Builds the new version from pieces of the old one and from new audio.
#[derive(Default)]
struct Edit {
    new: Vec<f32>,
    older: Option<Vec<f32>>,
    added: Vec<Added>,
    removed: Vec<Stretch>,
    changed_at: Vec<Stretch>,
}

impl Edit {
    fn keep(&mut self, values: &[f32]) {
        self.new.extend_from_slice(values);
    }

    fn add(&mut self, values: &[f32]) {
        self.add_from(Origin::New, values);
    }

    fn add_from(&mut self, origin: Origin, values: &[f32]) {
        let start = seconds(self.new.len());
        self.new.extend_from_slice(values);
        let stretch = (start, seconds(self.new.len()));
        self.added.push(Added { stretch, origin });
        self.changed_at.push(stretch);
    }

    /// Records that the old version plays bins `from..to` and this one does not.
    fn remove(&mut self, from: usize, to: usize) {
        let at = seconds(self.new.len());
        self.removed.push((seconds(from), seconds(to)));
        self.changed_at.push((at, at));
    }

    fn finish(self, kind: Kind, old: Vec<f32>) -> Case {
        let edit = if kind.is_change() {
            self
        } else {
            Self {
                new: self.new,
                ..Self::default()
            }
        };
        Case {
            kind,
            old,
            new: edit.new,
            older: edit.older,
            added: edit.added,
            removed: edit.removed,
            changed_at: edit.changed_at,
        }
    }
}

struct Playlist {
    values: Vec<f32>,
    /// The first bin of each video, and the length of the cycle.
    starts: Vec<usize>,
}

fn playlist(generator: &mut Generator) -> Playlist {
    let mut values = Vec::new();
    let mut starts = vec![0];
    for index in 0..VIDEOS {
        let length = generator.between(VIDEO_SECONDS.0, VIDEO_SECONDS.1);
        values.extend(video(
            generator,
            length,
            index % FLAT_EVERY == FLAT_EVERY - 1,
        ));
        values.extend(silence(SILENCE_SECONDS));
        starts.push(values.len());
    }
    Playlist { values, starts }
}

fn song(generator: &mut Generator, length: f64) -> Vec<f32> {
    [video(generator, length, false), silence(SILENCE_SECONDS)].concat()
}

/// Makes the start of two stretches rise and fall alike.
fn make_alike(generator: &mut Generator, first: &mut [f32], second: &mut [f32]) {
    let length = bins(ALIKE_SECONDS).min(first.len()).min(second.len());
    let steps = first[..length]
        .chunks_mut(bins(ALIKE_STEP_SECONDS))
        .zip(second[..length].chunks_mut(bins(ALIKE_STEP_SECONDS)));
    for (first, second) in steps {
        let level = generator.between(-ALIKE_DEPTH, ALIKE_DEPTH) as f32;
        first.iter_mut().chain(second).for_each(|value| {
            // Silence between videos stays silent.
            if *value > 0.0 {
                *value += level;
            }
        });
    }
}

/// Makes a case. The same kind and seed always give the same case.
pub fn case(kind: Kind, seed: u64) -> Case {
    let mut generator = Generator::new(seed);
    let Playlist { mut values, starts } = playlist(&mut generator);
    // Away from the ends, so that three places and two videos always fit.
    let index = generator.below(VIDEOS / 3) + 2;
    let at = starts[index];
    let next = starts[index + 1];
    let after_two = starts[index + 2];
    let mut edit = Edit::default();
    match kind {
        Kind::Unchanged | Kind::UnchangedLouder | Kind::UnchangedNoisy => edit.keep(&values),
        Kind::Slip | Kind::SlipBack | Kind::SlipInFlat | Kind::LongSlip => {
            let length = if kind == Kind::LongSlip {
                LONG_SLIP_SECONDS
            } else {
                SLIP_SECONDS
            };
            let slipping = if kind == Kind::SlipInFlat {
                FLAT_EVERY * (generator.below(VIDEOS / FLAT_EVERY - 1) + 1) - 1
            } else {
                index
            };
            let from = usize::midpoint(starts[slipping], starts[slipping + 1]);
            let to = from + bins(length);
            let slipped = [&values[..from], &values[to..]].concat();
            if kind == Kind::SlipBack {
                edit.keep(&values);
                return edit.finish(kind, slipped);
            }
            edit.keep(&slipped);
        }
        Kind::Insertion | Kind::InsertionLouder | Kind::InsertionNoisy => {
            edit.keep(&values[..at]);
            edit.add(&song(&mut generator, SONG_SECONDS));
            edit.keep(&values[at..]);
        }
        Kind::InsertionOfThree => {
            let songs: Vec<f32> = (0..3)
                .flat_map(|_| song(&mut generator, SONG_SECONDS))
                .collect();
            edit.keep(&values[..at]);
            edit.add(&songs);
            edit.keep(&values[at..]);
        }
        Kind::LongInsertionAlike => {
            let mut songs = Vec::new();
            for video in 0..LONG_ADDITION_VIDEOS {
                let mut song = song(&mut generator, SONG_SECONDS);
                let old = index + 5 + 3 * video;
                make_alike(
                    &mut generator,
                    &mut values[starts[old]..starts[old + 1]],
                    &mut song,
                );
                songs.extend(song);
            }
            edit.keep(&values[..at]);
            edit.add(&songs);
            edit.keep(&values[at..]);
        }
        Kind::RepeatedInsertion => {
            let clip = song(&mut generator, SONG_SECONDS);
            let places = [index, index + 9, index + 18].map(|place| starts[place]);
            let mut from = 0;
            for place in places {
                edit.keep(&values[from..place]);
                edit.add(&clip);
                from = place;
            }
            edit.keep(&values[from..]);
        }
        Kind::CopiedVideo => {
            let place = starts[index + 15];
            edit.keep(&values[..place]);
            edit.add_from(Origin::OldVersion, &values[at..next]);
            edit.keep(&values[place..]);
        }
        Kind::ReturningVideo => {
            let video = song(&mut generator, SONG_SECONDS);
            let place = starts[index + 9];
            edit.older = Some([&values[..place], &video, &values[place..]].concat());
            edit.keep(&values[..at]);
            edit.add_from(Origin::OlderVersion, &video);
            edit.keep(&values[at..]);
        }
        Kind::RecurringVideo | Kind::RecurringBeforeNew | Kind::RecurringInsideNew => {
            let clip = song(&mut generator, SONG_SECONDS);
            let places = [index + 5, index + 10, index + 15].map(|place| starts[place]);
            let old = [
                &values[..places[0]],
                &clip,
                &values[places[0]..places[1]],
                &clip,
                &values[places[1]..places[2]],
                &clip,
                &values[places[2]..],
            ]
            .concat();
            edit.keep(&old[..at]);
            if kind == Kind::RecurringInsideNew {
                edit.add(&song(&mut generator, SONG_SECONDS));
            }
            edit.add_from(Origin::OldVersion, &clip);
            if kind != Kind::RecurringVideo {
                edit.add(&song(&mut generator, SONG_SECONDS));
            }
            edit.keep(&old[at..]);
            return edit.finish(kind, old);
        }
        Kind::Replacement => {
            edit.keep(&values[..at]);
            edit.remove(at, after_two);
            edit.add(&song(&mut generator, SONG_SECONDS));
            edit.keep(&values[after_two..]);
        }
        Kind::NearLengthVideo => {
            let to = next - bins(SILENCE_SECONDS);
            edit.keep(&values[..at]);
            edit.remove(at, to);
            let length = seconds(to - at) + NEAR_SECONDS;
            edit.add(&video(&mut generator, length, false));
            edit.keep(&values[to..]);
        }
        Kind::EqualLength60 | Kind::EqualLength90 | Kind::EqualLengthVideo => {
            let (from, to) = match kind {
                Kind::EqualLength60 => inside(at, next, 60.0),
                Kind::EqualLength90 => inside(at, next, 90.0),
                _ => (at, next - bins(SILENCE_SECONDS)),
            };
            edit.keep(&values[..from]);
            edit.remove(from, to);
            edit.add(&video(&mut generator, seconds(to - from), false));
            edit.keep(&values[to..]);
        }
        Kind::Shrinkage => {
            edit.keep(&values[..at]);
            edit.remove(at, after_two);
            edit.keep(&values[after_two..]);
        }
    }
    edit.finish(kind, values)
}

/// The middle `length` seconds of a video, or all of a shorter one.
fn inside(start: usize, next: usize, length: f64) -> (usize, usize) {
    let end = next - bins(SILENCE_SECONDS);
    let length = bins(length).min(end - start);
    let from = start + (end - start - length) / 2;
    (from, from + length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_case_is_the_same_every_time() {
        let (first, second) = (case(Kind::Insertion, 3), case(Kind::Insertion, 3));

        assert_eq!(first.new, second.new);
        assert_ne!(first.new, case(Kind::Insertion, 4).new);
    }

    #[test]
    fn the_answers_explain_the_change_of_length() {
        let total = |stretches: &[Stretch]| -> f64 {
            stretches.iter().map(|(start, end)| end - start).sum()
        };
        for kind in Kind::ALL.into_iter().filter(|kind| kind.is_change()) {
            let case = case(kind, 1);

            let added: Vec<Stretch> = case.added.iter().map(|added| added.stretch).collect();
            let change = seconds(case.new.len()) - seconds(case.old.len());

            assert!(
                (total(&added) - total(&case.removed) - change).abs() < 1e-6,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn what_is_not_a_change_has_no_answers() {
        for kind in Kind::ALL.into_iter().filter(|kind| !kind.is_change()) {
            let case = case(kind, 1);

            assert!(case.added.is_empty() && case.removed.is_empty(), "{kind:?}");
            assert!(case.changed_at.is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn a_slip_leaves_out_its_seconds() {
        let short = case(Kind::Slip, 2);
        let back = case(Kind::SlipBack, 2);

        assert_eq!(short.old.len() - short.new.len(), 41);
        assert_eq!(back.new.len() - back.old.len(), 41);
    }
}
